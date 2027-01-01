//! The Preferences dialog: the line of the path cache and of the tutorials, the keyboard after
//! the Clear question, when the disk limit counts and the row of the answer to later imports.

use crate::dialogs::tilt_dialog::tab_until;
use crate::holder::answer_holder;
use crate::scrolling::{scroll_to, turn_down, turn_everywhere};
use crate::wrapping::wraps_at_words;
use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::{
    AccessibleLiveness, AccessibleRole, BatchModel, Calls, KeyboardHolder, KeyboardModel,
    PreferencesDialogUnit, PreferencesModel, click, exists, find, find_id, focus_path,
    keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use pleochroma_rules::SlintTree;
use slint::ComponentHandle as _;

/// The scrolled area of the dialog.
const LIST: &str = "PreferencesDialog::pref-scroll";

#[test]
fn the_path_cache_line_is_read_out_as_an_error() {
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        let model = ui.global::<PreferencesModel>();
        model.set_path_cache_available(true);
        model.set_dialog_open(true);
        pump(100);
        let show = |text: &str, is_error: bool| {
            model.set_path_cache_status(text.into());
            model.set_path_cache_status_is_error(is_error);
            pump(100);
            scroll_to(&ui, LIST, "Larger Handles");
        };
        let live = |text: &str| find(&ui, AccessibleRole::Text, text).accessible_live_region();
        let failed = "The path cache could not be cleared: x";
        let cleared = "Cleared 2 path caches.";

        show("", false);
        assert!(exists(&ui, "Clear Path Cache"));
        assert!(!exists(&ui, failed));
        assert!(!exists(&ui, cleared));

        show(failed, true);
        assert_eq!(live(failed), Some(AccessibleLiveness::Assertive));

        show(cleared, false);
        assert_eq!(live(cleared), Some(AccessibleLiveness::Polite));

        show("", false);
        assert!(!exists(&ui, failed));
        assert!(!exists(&ui, cleared));

        model.set_path_cache_available(false);
        show(cleared, false);
        assert!(!exists(&ui, cleared));
        assert!(!exists(&ui, "Clear Path Cache"));
    });
}

/// Without a path cache its rows are not there at all; the stored switch keeps its value.
#[test]
fn without_the_path_cache_its_rows_are_not_shown() {
    const ROWS: [&str; 4] = [
        "Speed Up Still Views With a Path Cache",
        "Path Cache Folder",
        "Path Cache Disk Limit in Gigabytes",
        "Clear Path Cache",
    ];
    on_ui_thread(|| {
        for available in [false, true] {
            let ui = PreferencesDialogUnit::new().expect("the unit builds");
            let model = ui.global::<PreferencesModel>();
            model.set_path_cache_viewport(true);
            model.set_path_cache_available(available);
            model.set_dialog_open(true);
            pump(100);
            let mut seen = [false; 4];
            let mut turns = 0;
            loop {
                for (row, label) in ROWS.iter().enumerate() {
                    seen[row] |= exists(&ui, label);
                }
                if exists(&ui, "Larger Handles") {
                    break;
                }
                assert!(turns < 200, "the next section never came into view");
                turn_down(&ui, LIST);
                turns += 1;
            }
            assert_eq!(seen, [available; 4]);
            assert!(model.get_path_cache_viewport(), "{available}");
        }
    });
}

/// `FixedTestFont` breaks a text only at its own line breaks, so the growth of the line is shown
/// with a text of three lines and the wrapping is read from the note's source.
#[test]
fn a_long_failure_wraps_under_the_tutorial_buttons() {
    assert!(wraps_at_words(
        "ui/components/editor_inspector/wrap_note.slint",
        "note_text"
    ));
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        let model = ui.global::<PreferencesModel>();
        model.set_dialog_open(true);
        pump(100);
        let done = "Tutorial progress was reset.";
        assert!(!exists(&ui, done));

        let note = |text: &str| {
            model.set_tutorial_feedback(text.into());
            pump(100);
            scroll_to(&ui, LIST, text);
            find(&ui, AccessibleRole::Text, text)
        };
        let one_line = note(done).size().height;
        let lines = note("Could not save the change:\nthe settings file\nis read-only.");
        assert!(lines.size().height >= 3.0f32.mul_add(one_line, -0.5));

        // A note that does not wrap is as wide as its text and leaves the card.
        let long = note(&format!("Could not save the change: {}", "x".repeat(80)));
        let list = find_id(&ui, LIST);
        let end = long.absolute_position().x + long.size().width;
        let edge = list.absolute_position().x + list.size().width;
        assert!(end <= edge, "{end} {edge}");
    });
}

#[test]
fn escape_closes_preferences_after_the_clear_question() {
    on_ui_thread(|| {
        for (way, cleared) in [("Escape", 0), ("Clear", 1), ("Cancel", 0)] {
            let ui = PreferencesDialogUnit::new().expect("the unit builds");
            answer_holder!(ui);
            let model = ui.global::<PreferencesModel>();
            let clears = Calls::<()>::default();
            let sink = clears.sink();
            model.on_clear_path_cache(move || sink(()));
            model.set_path_cache_available(true);
            model.set_dialog_open(true);
            pump(100);
            scroll_to(&ui, LIST, "Clear Path Cache");
            turn_down(&ui, LIST);
            click(&find(&ui, AccessibleRole::Button, "Clear Path Cache"));
            assert!(exists(&ui, "Clear"), "{way}");

            if way == "Escape" {
                keys(&ui, "Escape");
            } else {
                click(&find(&ui, AccessibleRole::Button, way));
            }
            pump(0);
            pump(100);
            pump(100);
            assert_eq!(clears.take().len(), cleared, "{way}");
            assert!(!exists(&ui, "Clear"), "{way}");
            assert!(model.get_dialog_open(), "{way}");

            keys(&ui, "Escape");
            pump(0);
            assert!(!model.get_dialog_open(), "{way}");
        }
    });
}

#[test]
fn the_preferences_row_shows_and_reports_the_import_answer() {
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        let batch = ui.global::<BatchModel>();
        batch.set_preview_import_choice(3);
        let picked = Calls::<i32>::default();
        batch.on_import_choice_picked(picked.sink());
        ui.global::<PreferencesModel>().set_dialog_open(true);
        pump(100);
        scroll_to(&ui, LIST, "Previews After an Import");
        let row = || find(&ui, AccessibleRole::Combobox, "Previews After an Import");
        let shown = || row().accessible_value().map(|value| value.to_string());
        assert_eq!(shown().as_deref(), Some("Skip"));

        let in_row = || {
            focus_path(&ui)
                .iter()
                .any(|id| id == "PreferencesDialog::import-choice")
        };
        let mut presses = 0;
        while !in_row() {
            assert!(presses < 60, "Tab never reached the import row");
            keys(&ui, "Tab");
            presses += 1;
        }
        for _ in 0..3 {
            keys(&ui, "Up");
        }
        pump(100);
        assert_eq!(picked.take(), [2, 1, 0]);
        assert_eq!(shown().as_deref(), Some("Ask Me"));

        batch.set_preview_import_choice(4);
        pump(100);
        assert_eq!(shown().as_deref(), Some("Quick (Ray-Traced)"));
        let description = row().accessible_description().unwrap_or_default();
        assert!(description.contains("Skip makes none."), "{description}");
    });
}

/// The two controls drawn by hand name themselves with the visible word, say their state and
/// take Space, Return and a click.
#[test]
fn a_preference_switch_says_its_state_and_its_hint() {
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        let model = ui.global::<PreferencesModel>();
        model.set_simple_mode(true);
        let contrast = Calls::<bool>::default();
        model.on_high_contrast_changed(contrast.sink());
        let interface = Calls::<bool>::default();
        model.on_simple_mode_changed(interface.sink());
        model.set_dialog_open(true);
        pump(100);
        let switch = || find(&ui, AccessibleRole::Checkbox, "High Contrast");
        assert_eq!(switch().accessible_checkable(), Some(true));
        assert_eq!(switch().accessible_checked(), Some(false));
        assert_eq!(switch().accessible_enabled(), Some(true));
        let said = switch().accessible_description().unwrap_or_default();
        assert!(
            said.starts_with("Near-black surfaces, white text and bright accents. "),
            "{said}"
        );
        assert!(said.ends_with("keep their own subtle borders."), "{said}");

        tab_until(&ui, "PreferenceSwitch");
        keys(&ui, "Space");
        keys(&ui, "Return");
        keys(&ui, "A");
        assert_eq!(contrast.take(), [true, false]);

        scroll_to(&ui, LIST, "High Contrast");
        let before = focus_path(&ui);
        click(&switch());
        pump(0);
        assert_eq!(contrast.take(), [true]);
        assert_eq!(focus_path(&ui), before);

        pump(600);
        let advanced = || find(&ui, AccessibleRole::RadioButton, "Advanced");
        scroll_to(&ui, LIST, "Advanced");
        assert_eq!(advanced().accessible_checked(), Some(false));
        click(&advanced());
        pump(0);
        assert_eq!(advanced().accessible_checked(), Some(true));
        assert_eq!(interface.take(), [false]);
        assert!(focus_path(&ui).iter().any(|id| id.contains("ModeChoice")));

        let simple = find(&ui, AccessibleRole::RadioButton, "Simple");
        assert_eq!(simple.accessible_checked(), Some(false));
    });
}

#[test]
fn the_wheel_over_a_dialog_reaches_nothing_behind_it() {
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        let wheeled = Calls::<()>::default();
        let sink = wheeled.sink();
        ui.on_wheeled_behind(move || sink(()));
        ui.global::<PreferencesModel>().set_dialog_open(true);
        pump(100);
        turn_everywhere(&ui, "Preferences", LIST);
        assert_eq!(wheeled.take(), [] as [(); 0]);
    });
}

#[test]
fn the_welcome_button_says_when_the_dialog_opens() {
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        ui.global::<PreferencesModel>().set_dialog_open(true);
        pump(100);
        scroll_to(&ui, LIST, "Show the Welcome Tour Again");
        let button = find(&ui, AccessibleRole::Button, "Show the Welcome Tour Again");
        assert_eq!(
            button.accessible_description().unwrap_or_default().as_str(),
            "Show the welcome dialog again as soon as you close Preferences."
        );
    });

    let tree = SlintTree::new(&source("ui/components/app/window_state.slint"));
    let opens: Vec<String> = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == "welcome-open")
        .map(|binding| binding.value)
        .collect();
    let [open] = opens.as_slice() else {
        panic!("one binding says when the welcome dialog opens, found {opens:?}");
    };
    assert!(
        open.contains("PreferencesModel.first_run_tour_pending"),
        "{open}"
    );
    assert!(open.contains("!PreferencesModel.dialog_open"), "{open}");
}

/// The shield of the card does not take the wheel away from the list.
#[test]
fn a_list_in_a_dialog_still_scrolls() {
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        ui.global::<PreferencesModel>().set_dialog_open(true);
        pump(100);
        let heading = find(&ui, AccessibleRole::Text, "Appearance");
        let before = heading.absolute_position().y;
        for _ in 0..3 {
            turn_down(&ui, LIST);
        }
        pump(500);
        let after = heading.absolute_position().y;
        assert!(after < before, "{before} then {after}");
    });
}

#[test]
fn typing_a_longer_limit_never_applies_its_first_digits() {
    on_ui_thread(|| {
        let ui = PreferencesDialogUnit::new().expect("the unit builds");
        let model = ui.global::<PreferencesModel>();
        model.set_path_cache_available(true);
        model.set_path_cache_limit_text("50".into());
        model.set_dialog_open(true);
        let entered = Calls::<(String, bool)>::default();
        let sink = entered.sink();
        let weak = ui.as_weak();
        model.on_path_cache_limit_entered(move || {
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<PreferencesModel>();
                sink((
                    model.get_path_cache_limit_text().to_string(),
                    model.get_dialog_open(),
                ));
            }
        });
        pump(100);

        let in_field = || focus_path(&ui).iter().any(|id| id == "FollowField::edit");
        let mut presses = 0;
        while !in_field() {
            assert!(presses < 100, "Tab never reached the limit field");
            keys(&ui, "Tab");
            presses += 1;
        }
        keys(&ui, "Ctrl+A");
        type_text(&ui, "120");
        assert_eq!(entered.take(), []);
        assert_eq!(model.get_path_cache_limit_text().as_str(), "120");

        keys(&ui, "Return");
        assert_eq!(entered.take(), [("120".to_owned(), true)]);

        keys(&ui, "Ctrl+A");
        type_text(&ui, "7");
        keys(&ui, "Tab");
        assert_eq!(entered.take(), [("7".to_owned(), true)]);

        keys(&ui, "Shift+Tab");
        keys(&ui, "Ctrl+A");
        type_text(&ui, "8");
        click(&find(&ui, AccessibleRole::Button, "Done"));
        pump(100);
        assert_eq!(entered.take().last(), Some(&("8".to_owned(), false)));
    });
}
