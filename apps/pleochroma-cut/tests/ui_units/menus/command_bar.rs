//! The command bar's File, Baseline and Auto-Solve menus.

use pleochroma_cut_ui_units::{
    AccessibleRole, BaselineModel, Calls, CommandModel, EditorCommandBarUnit, EditorModel,
    ElementHandle, GuideModel, PreferencesModel, click, exists, find, focus_path, holds_focus,
    keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, SharedString};

use crate::commands::answer_commands;
use crate::keyboard_step::answer_steps;

const NEEDS_BASELINE: &str = "Press Set as Baseline first.";
const BASELINE_MENU: &str = "Baseline Menu";
const SOLVE_MENU: &str = "Auto-Solve Menu";

fn bar(refused: &[(&str, &str)]) -> EditorCommandBarUnit {
    let ui = EditorCommandBarUnit::new().expect("the unit is built");
    answer_steps(&ui);
    answer_commands(&ui, refused);
    pump(0);
    ui
}

fn button(ui: &EditorCommandBarUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

/// Clicks the control, after enough mock time that it is no double click.
fn press(ui: &EditorCommandBarUnit, label: &str) {
    pump(600);
    click(&button(ui, label));
    pump(0);
}

fn described(ui: &EditorCommandBarUnit, label: &str) -> String {
    button(ui, label)
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

const FILE_MENU: &str = "File Menu";
const LOCKED: &str = "Locked while the guide runs.";
const NOT_CLOSED: &str = "The stone is not closed.";
const SAVE_HINT: &str = "Save the whole design to its .psdd file and update its library entry.";
const GCS_ROW: &str = "Export as Gem Cut Studio (.gcs)...";
const COPY_ROW: &str = "Copy Cutting Instructions";

/// The rows of the File menu that run a command, with the command, in their order.
const FILE_ROWS: [(&str, &str); 10] = [
    ("New Design...", "file.new"),
    ("Open", "file.open"),
    ("Load Selected", "file.load_selected"),
    ("Save", "file.save"),
    ("Export Edited .asc", "file.export_asc"),
    (COPY_ROW, "file.copy_instructions"),
    ("Export Cutting Sheet (HTML)...", "file.export_cutting_sheet"),
    ("Export Cutting Sheet (PDF)...", "file.export_cutting_sheet_pdf"),
    ("Export Diagram (PNG)...", "file.export_diagram"),
    (GCS_ROW, "file.export_gcs"),
];

#[test]
fn a_locked_file_row_gives_the_reason_and_runs_nothing() {
    on_ui_thread(|| {
        let refused = [
            "file.new",
            "file.open",
            "file.save",
            "file.export_asc",
            "file.export_gcs",
            "file.copy_instructions",
        ]
        .map(|id| (id, LOCKED));
        let ui = bar(&refused);
        let runs = Calls::<SharedString>::default();
        ui.global::<CommandModel>().on_run(runs.sink());

        press(&ui, "File");
        for label in [
            "New Design...",
            "Open",
            "Save",
            "Export Edited .asc",
            GCS_ROW,
            COPY_ROW,
        ] {
            assert_eq!(button(&ui, label).accessible_enabled(), Some(false), "{label}");
            assert_eq!(described(&ui, label), LOCKED, "{label}");
        }
        press(&ui, "Save");
        button(&ui, "Save").invoke_accessible_default_action();
        pump(0);
        assert_eq!(runs.take(), [] as [slint::SharedString; 0]);
        keys(&ui, "Escape");
        pump(0);

        answer_commands(&ui, &[]);
        pump(0);
        for (label, command) in FILE_ROWS {
            press(&ui, "File");
            if label == "Save" {
                assert_eq!(described(&ui, label), SAVE_HINT);
            }
            press(&ui, label);
            assert_eq!(runs.take(), [SharedString::from(command)], "{label}");
            assert!(!exists(&ui, FILE_MENU), "{label}");
        }

        let editor = ui.global::<EditorModel>();
        for (text, problem, told) in [
            (NOT_CLOSED, true, 1),
            (NOT_CLOSED, false, 0),
            ("", true, 0),
        ] {
            editor.set_status_text(text.into());
            editor.set_status_is_problem(problem);
            pump(0);
            let said = described(&ui, "File");
            assert_eq!(said.matches(NOT_CLOSED).count(), told, "{said}");
            assert_eq!(said.contains("Save still works"), told == 1, "{said}");
        }
    });
}

#[test]
fn the_file_menu_offers_the_gem_cut_studio_export_in_advanced_only() {
    on_ui_thread(|| {
        let ui = bar(&[]);
        for simple in [false, true] {
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            pump(0);
            press(&ui, "File");
            assert!(exists(&ui, COPY_ROW), "simple {simple}");
            for (label, _) in FILE_ROWS {
                assert_eq!(
                    exists(&ui, label),
                    label != GCS_ROW || !simple,
                    "{label}, simple {simple}"
                );
            }
            keys(&ui, "Escape");
            pump(0);
        }
    });
}

#[test]
fn the_baseline_menu_is_whole_and_its_rows_say_why_they_are_grey() {
    on_ui_thread(|| {
        let ui = bar(&[("solve.compare", NEEDS_BASELINE)]);
        // A 600 px panel: two rows.
        ui.set_available(576.0);
        pump(0);
        let runs = Calls::<SharedString>::default();
        ui.global::<CommandModel>().on_run(runs.sink());
        let measured = Calls::<()>::default();
        let sink = measured.sink();
        let baseline = ui.global::<BaselineModel>();
        baseline.on_measure_tilt(move || sink(()));

        press(&ui, "Baseline");
        let menu = find(&ui, AccessibleRole::List, BASELINE_MENU);
        assert!((menu.size().width - 276.0).abs() < 0.5, "{}", menu.size().width);
        assert!(exists(&ui, "No Baseline yet"));
        for label in ["Compare to Baseline", "Measure Tilt"] {
            assert_eq!(button(&ui, label).accessible_enabled(), Some(false), "{label}");
            assert_eq!(described(&ui, label), NEEDS_BASELINE, "{label}");
        }
        press(&ui, "Set as Baseline");
        assert_eq!(runs.take(), [SharedString::from("solve.snapshot")]);
        assert!(!exists(&ui, BASELINE_MENU));

        answer_commands(&ui, &[]);
        baseline.set_has_baseline(true);
        baseline.set_label("Baseline: opened 4 min ago".into());
        pump(0);
        press(&ui, "Baseline");
        assert!(exists(&ui, "Baseline: opened 4 min ago"));
        press(&ui, "Compare to Baseline");
        assert_eq!(runs.take(), [SharedString::from("solve.compare")]);
        assert!(!exists(&ui, BASELINE_MENU));

        press(&ui, "Baseline");
        press(&ui, "Measure Tilt");
        baseline.set_measuring_tilt(true);
        pump(0);
        press(&ui, "Baseline");
        press(&ui, "Stop Measuring");
        assert_eq!(measured.take().len(), 2);
        assert!(!exists(&ui, BASELINE_MENU));
    });
}

#[test]
fn the_baseline_button_opens_the_menu_and_the_lesson_lock_holds_it() {
    on_ui_thread(|| {
        let ui = bar(&[]);
        let expanded = || button(&ui, "Baseline").accessible_expanded();
        assert_eq!(expanded(), Some(false));
        press(&ui, "Baseline");
        assert_eq!(expanded(), Some(true));
        press(&ui, "Baseline");
        assert_eq!(expanded(), Some(false));
        assert!(!exists(&ui, BASELINE_MENU));

        let guide = ui.global::<GuideModel>();
        guide.set_step_index(-1);
        guide.set_open(true);
        pump(0);
        press(&ui, "Baseline");
        button(&ui, "Baseline").invoke_accessible_default_action();
        pump(0);
        assert!(!exists(&ui, BASELINE_MENU));
        assert_eq!(described(&ui, "Baseline"), guide.get_locked_hint().as_str());

        guide.set_open(false);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert!(!exists(&ui, "Baseline"));
    });
}

#[test]
fn a_press_elsewhere_closes_the_menu_and_reaches_nothing_else() {
    on_ui_thread(|| {
        let ui = bar(&[]);
        ui.global::<EditorModel>().set_can_undo(true);
        let runs = Calls::<SharedString>::default();
        ui.global::<CommandModel>().on_run(runs.sink());
        let pictures = Calls::<()>::default();
        let sink = pictures.sink();
        ui.on_picture_pressed(move || sink(()));
        pump(0);
        let no_menu = || !exists(&ui, SOLVE_MENU) && !exists(&ui, BASELINE_MENU);

        for (opener, menu) in [("Auto-Solve", SOLVE_MENU), ("Baseline", BASELINE_MENU)] {
            for outside in ["Picture", "Undo"] {
                press(&ui, opener);
                assert!(exists(&ui, menu), "{opener}");
                press(&ui, outside);
                assert!(no_menu(), "{opener} then {outside}");
            }
        }
        assert_eq!(runs.take(), [] as [slint::SharedString; 0]);
        assert_eq!(pictures.take(), [] as [(); 0]);

        press(&ui, "Auto-Solve");
        press(&ui, "Baseline");
        assert!(no_menu());
        press(&ui, "Baseline");
        assert!(exists(&ui, BASELINE_MENU));
        assert!(!exists(&ui, SOLVE_MENU));
    });
}

#[test]
fn each_time_of_the_auto_solve_menu_is_stored_and_told_to_the_lesson() {
    on_ui_thread(|| {
        const ROWS: [(&str, i32, &str); 5] = [
            ("Auto-Solve Off", 0, "auto_solve_off"),
            ("Auto-Solve 150 ms", 150, "auto_solve_on"),
            ("Auto-Solve 300 ms", 300, "auto_solve_on"),
            ("Auto-Solve 1 s", 1000, "auto_solve_on"),
            ("Auto-Solve 3 s", 3000, "auto_solve_on"),
        ];
        let ui = bar(&[]);
        let events = Calls::<SharedString>::default();
        ui.global::<GuideModel>().on_event(events.sink());
        let editor = ui.global::<EditorModel>();

        for (label, budget, event) in ROWS {
            press(&ui, "Auto-Solve");
            press(&ui, label);
            assert_eq!(editor.get_auto_solve_budget_ms(), budget, "{label}");
            assert_eq!(events.take(), [SharedString::from(event)], "{label}");
            assert!(!exists(&ui, SOLVE_MENU), "{label}");

            press(&ui, "Auto-Solve");
            for (other, _, _) in ROWS {
                assert_eq!(
                    button(&ui, other).accessible_checked(),
                    Some(other == label),
                    "{label}: {other}"
                );
            }
            keys(&ui, "Escape");
            pump(0);
        }
    });
}

#[test]
fn a_locked_control_ignores_the_screen_reader_press() {
    on_ui_thread(|| {
        let ui = bar(&[]);
        let editor = ui.global::<EditorModel>();
        editor.set_auto_solve_budget_ms(300);
        let guide = ui.global::<GuideModel>();
        guide.set_step_index(-1);
        guide.set_open(true);
        pump(0);

        press(&ui, "Auto-Solve");
        button(&ui, "Auto-Solve").invoke_accessible_default_action();
        pump(0);
        assert!(!exists(&ui, SOLVE_MENU));
        assert_eq!(editor.get_auto_solve_budget_ms(), 300);
        assert_eq!(described(&ui, "Auto-Solve"), guide.get_locked_hint().as_str());
        for _ in 0..12 {
            keys(&ui, "Tab");
            assert!(!holds_focus(&ui, "SolveState::chev"), "{:?}", focus_path(&ui));
        }

        guide.set_open(false);
        pump(0);
        button(&ui, "Auto-Solve").invoke_accessible_default_action();
        pump(0);
        assert!(exists(&ui, SOLVE_MENU));
    });
}

/// The row that cancels the running solve: the one inside the menu, not the Solve button's.
fn cancel_row(ui: &EditorCommandBarUnit) -> ElementHandle {
    find(ui, AccessibleRole::List, SOLVE_MENU)
        .query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .match_predicate(|element| element.accessible_label().as_deref() == Some("Cancel Solve"))
        .find_first()
        .expect("the menu has a row that cancels")
}

#[test]
fn the_menu_cancels_a_running_solve_and_says_when_there_is_none() {
    on_ui_thread(|| {
        let ui = bar(&[]);
        let cancels = Calls::<()>::default();
        let sink = cancels.sink();
        let editor = ui.global::<EditorModel>();
        editor.on_solve_cancel(move || sink(()));

        press(&ui, "Auto-Solve");
        let row = cancel_row(&ui);
        assert_eq!(row.accessible_enabled(), Some(false));
        assert_eq!(
            row.accessible_description().as_deref(),
            Some("No solve is running.")
        );
        pump(600);
        click(&row);
        pump(0);
        assert_eq!(cancels.take(), [] as [(); 0]);
        keys(&ui, "Escape");
        pump(0);

        editor.set_solve_running(true);
        pump(0);
        press(&ui, "Auto-Solve");
        pump(600);
        click(&cancel_row(&ui));
        pump(0);
        assert_eq!(cancels.take().len(), 1);
        assert!(!exists(&ui, SOLVE_MENU));
    });
}

#[test]
fn the_auto_solve_menu_works_with_the_keyboard() {
    on_ui_thread(|| {
        let ui = bar(&[]);
        let editor = ui.global::<EditorModel>();
        editor.set_auto_solve_budget_ms(0);
        pump(0);
        let chevron = "SolveState::chev";
        for _ in 0..12 {
            if holds_focus(&ui, chevron) {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, chevron), "{:?}", focus_path(&ui));
        let before = focus_path(&ui);

        keys(&ui, "Space");
        pump(0);
        assert!(exists(&ui, SOLVE_MENU));
        for key in ["Down", "Down", "Return"] {
            keys(&ui, key);
        }
        pump(0);
        assert_eq!(editor.get_auto_solve_budget_ms(), 300);
        assert_eq!(focus_path(&ui), before);

        keys(&ui, "Down");
        pump(0);
        assert!(exists(&ui, SOLVE_MENU));
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, SOLVE_MENU));
        assert_eq!(editor.get_auto_solve_budget_ms(), 300);
        assert_eq!(focus_path(&ui), before);
    });
}
