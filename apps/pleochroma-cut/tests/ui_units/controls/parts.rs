//! The small controls on their own: the segmented choice, the action button, the segment pill,
//! the mode pills of the Angle Sweep, the compact buttons and the critical-angle bar.

use pleochroma_cut_ui_units::{
    AccessibleRole, ActionButtonUnit, Calls, ChipToggleUnit, ChoiceSegUnit, CompactControlsUnit,
    CriticalAngleBarUnit, ElementHandle, FooterButtonUnit, PreferenceSwitchUnit, SegmentPillUnit,
    SweepModePillsUnit,
    SweepModel, TextLinkUnit, ToggleRowUnit, click, click_at, element_holds_keyboard, exists, find,
    find_id, focus_path, holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

use super::command_bar::point_away;

const HINT: &str = "What the tier meets.";

/// A greyed switch of the Preferences says why, is passed by Tab and changes nothing.
#[test]
fn a_disabled_preference_switch_says_why() {
    on_ui_thread(|| {
        let ui = PreferenceSwitchUnit::new().expect("the unit is built");
        let flipped = Calls::<()>::default();
        let sink = flipped.sink();
        ui.on_toggled(move || sink(()));
        ui.set_enabled(false);
        ui.set_reason("Not on this computer.".into());
        pump(0);
        let switch = || find(&ui, AccessibleRole::Checkbox, "Unit Switch");
        assert_eq!(switch().accessible_enabled(), Some(false));
        let said = switch().accessible_description().unwrap_or_default();
        assert!(said.ends_with("Not on this computer."), "{said}");

        keys(&ui, "Tab");
        assert!(
            !focus_path(&ui)
                .iter()
                .any(|id| id.contains("PreferenceSwitch"))
        );
        keys(&ui, "Space");
        click(&switch());
        switch().invoke_accessible_default_action();
        pump(0);
        assert_eq!(flipped.take().len(), 0);

        ui.set_enabled(true);
        pump(0);
        switch().invoke_accessible_default_action();
        assert_eq!(flipped.take().len(), 1);
    });
}

/// A greyed compact button takes the click for itself, never the row behind it.
#[test]
fn a_greyed_compact_button_keeps_the_pointer() {
    on_ui_thread(|| {
        for usable in [true, false] {
            let ui = CompactControlsUnit::new().expect("the unit is built");
            ui.set_usable(usable);
            let pressed = Calls::<SharedString>::default();
            ui.on_pressed(pressed.sink());
            let rows = Calls::<()>::default();
            let sink = rows.sink();
            ui.on_row_clicked(move || sink(()));
            pump(0);
            let button = find(&ui, AccessibleRole::Button, "Up");
            let icon = find(&ui, AccessibleRole::Button, "Remove this tier");
            let (button_says, icon_says) = if usable {
                ("Move this tier up.", "Remove this tier")
            } else {
                ("This tier is the first.", "This tier is the first.")
            };
            assert_eq!(button.accessible_description().as_deref(), Some(button_says));
            assert_eq!(icon.accessible_description().as_deref(), Some(icon_says));

            click(&button);
            pump(600);
            click(&icon);
            pump(600);
            point_away(&ui);
            for control in [&button, &icon] {
                keys(&ui, "Tab");
                if usable {
                    assert!(element_holds_keyboard(&ui, control));
                } else {
                    assert!(!keyboard_is_held(&ui), "Tab stops at a greyed button");
                }
                keys(&ui, "Space");
            }
            button.invoke_accessible_default_action();
            icon.invoke_accessible_default_action();
            pump(0);

            let expected: &[&str] = if usable {
                &["button", "icon", "button", "icon", "button", "icon"]
            } else {
                &[]
            };
            assert_eq!(pressed.take(), expected);
            assert_eq!(rows.take(), [] as [(); 0]);
            click_at(&ui, 290.0, 50.0);
            assert_eq!(rows.take(), [()]);
        }
    });
}

/// The margin bar reads as one sentence: the margin, the verdict and what it means.
#[test]
fn the_margin_bar_can_be_read_whole() {
    const CROWN: &str = " For a crown facet this is an estimate: it follows one ray through this \
        facet and the main pavilion facet.";
    on_ui_thread(|| {
        let ui = CriticalAngleBarUnit::new().expect("the unit is built");
        ui.set_margin_text("+5.2\u{b0}".into());
        let levels = [
            (
                0,
                "Safe",
                "This angle is at least 2\u{b0} past the critical angle, so the facet reflects \
                 the light back.",
            ),
            (
                1,
                "Marginal: under 2\u{b0} to spare",
                "This angle is less than 2\u{b0} past the critical angle. That leaves little \
                 room for an edit, for cutting tolerance or for another material.",
            ),
            (
                2,
                "Windows: light leaks out",
                "This angle is below the critical angle. Light leaks out through the facet \
                 instead of reflecting back to your eye.",
            ),
        ];
        let below = || find_id(&ui, "CriticalAngleBarUnit::below").absolute_position().y;
        for (level, verdict, detail) in levels {
            for (estimate, extra) in [(false, ""), (true, CROWN)] {
                ui.set_level(level);
                ui.set_is_estimate(estimate);
                pump(0);
                let label = format!(
                    "Margin over the critical angle +5.2\u{b0}. {verdict}. {detail}{extra}"
                );
                let bar = find(&ui, AccessibleRole::Text, &label);
                assert_eq!(bar.accessible_label().as_deref(), Some(label.as_str()));
                // The drawn texts are not read out a second time.
                assert!(!exists(&ui, verdict), "{verdict} is read twice");
                assert!((below() - 24.0).abs() < 0.1, "the bar is {} high", below());
            }
        }

        ui.set_level(-1);
        ui.set_is_estimate(false);
        pump(0);
        for (_, verdict, detail) in levels {
            let label =
                format!("Margin over the critical angle +5.2\u{b0}. {verdict}. {detail}");
            assert!(!exists(&ui, &label));
        }
        assert!(below().abs() < 0.1, "the hidden bar is {} high", below());
    });
}

/// Both footer buttons that stay are pressed by click, Space and Return.
#[test]
fn the_footer_buttons_keep_their_two_looks() {
    on_ui_thread(|| {
        let ui = FooterButtonUnit::new().expect("the unit is built");
        let plain = Calls::<()>::default();
        let sink = plain.sink();
        ui.on_plain_pressed(move || sink(()));
        let destructive = Calls::<()>::default();
        let sink = destructive.sink();
        ui.on_destructive_pressed(move || sink(()));
        pump(0);

        for (name, hint) in [("Cancel", "Keep the settings."), ("Confirm", "Reset the tab.")] {
            let button = find(&ui, AccessibleRole::Button, name);
            assert_eq!(button.accessible_description().as_deref(), Some(hint));
            click(&button);
            pump(600);
        }
        point_away(&ui);
        for _ in 0..2 {
            keys(&ui, "Tab");
            for chord in ["Space", "Return", "A"] {
                keys(&ui, chord);
            }
        }
        assert_eq!(plain.take().len(), 3);
        assert_eq!(destructive.take().len(), 3);
    });
}

/// A link has its own name when given one, and greyed it says why and takes no keyboard.
#[test]
fn a_text_link_has_a_name_a_reason_and_a_greyed_state() {
    on_ui_thread(|| {
        let ui = TextLinkUnit::new().expect("the unit is built");
        let pressed = Calls::<()>::default();
        let sink = pressed.sink();
        ui.on_pressed(move || sink(()));
        pump(0);
        let link = find(&ui, AccessibleRole::Button, "Reset to 100 %");
        assert_eq!(
            link.accessible_description().as_deref(),
            Some("Put the value back.")
        );
        ui.set_label("More".into());
        pump(0);
        let link = find(&ui, AccessibleRole::Button, "More");

        ui.set_reason("Not while a guide runs.".into());
        ui.set_link_enabled(false);
        pump(0);
        assert_eq!(link.accessible_enabled(), Some(false));
        assert_eq!(
            link.accessible_description().as_deref(),
            Some("Not while a guide runs.")
        );
        click(&link);
        point_away(&ui);
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(pressed.take(), [] as [(); 0]);
        let held = focus_path(&ui);
        assert!(!held.iter().any(|name| name.contains("TextLink")), "{held:?}");
    });
}

fn unit() -> (ChoiceSegUnit, Calls<i32>) {
    let ui = ChoiceSegUnit::new().expect("the unit is built");
    let calls = Calls::default();
    ui.on_selected(calls.sink());
    pump(0);
    (ui, calls)
}

fn segment(ui: &ChoiceSegUnit, name: &str) {
    click(&find(ui, AccessibleRole::RadioButton, name));
    pump(600);
}

fn value(ui: &ChoiceSegUnit) -> String {
    find(ui, AccessibleRole::TextInput, "Value")
        .accessible_value()
        .map_or_default(String::from)
}

fn description(ui: &ChoiceSegUnit) -> String {
    find(ui, AccessibleRole::Groupbox, "Meets")
        .accessible_description()
        .map_or_default(String::from)
}

#[test]
fn a_clicked_segment_holds_the_keyboard() {
    on_ui_thread(|| {
        // A click takes the keyboard, and Tab goes on from there.
        let (ui, calls) = unit();
        segment(&ui, "Scale");
        assert_eq!(calls.take(), [1]);
        keys(&ui, "Space");
        assert_eq!(calls.take(), [1], "the keyboard is on Scale");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(calls.take(), [2], "the keyboard is on Depth");
        keys(&ui, "Tab");
        type_text(&ui, "0.5");
        pump(0);
        assert_eq!(value(&ui), "0.5");

        // Space and Return pick; another key does not.
        let (ui, calls) = unit();
        segment(&ui, "Depth");
        assert_eq!(calls.take(), [2]);
        keys(&ui, "Space");
        keys(&ui, "Return");
        keys(&ui, "A");
        assert_eq!(calls.take(), [2, 2]);

        // A list of reader names that is shorter than the labels.
        let (ui, _calls) = unit();
        ui.set_reader_labels(ModelRc::new(VecModel::from(vec![SharedString::from(
            "Unspecified Vertex",
        )])));
        pump(0);
        for name in ["Unspecified Vertex", "Scale", "Depth"] {
            drop(find(&ui, AccessibleRole::RadioButton, name));
        }

        // Switched off, with and without a reason.
        for (reason, said) in [("", HINT), ("Not now.", "Not now.")] {
            let (ui, calls) = unit();
            assert_eq!(description(&ui), HINT);
            ui.set_on(false);
            ui.set_reason(reason.into());
            pump(0);
            let scale = find(&ui, AccessibleRole::RadioButton, "Scale");
            assert_eq!(scale.accessible_enabled(), Some(false));
            segment(&ui, "Scale");
            scale.invoke_accessible_default_action();
            pump(0);
            assert_eq!(calls.take(), Vec::<i32>::new());
            point_away(&ui);
            keys(&ui, "Tab");
            type_text(&ui, "7");
            pump(0);
            assert_eq!(value(&ui), "7", "Tab passes the greyed choice");
            assert_eq!(description(&ui), said);
        }
    });
}

fn texts(items: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|item| SharedString::from(*item))
            .collect::<Vec<_>>(),
    ))
}

/// Whether the segment is on, and what it says.
fn read_segment(ui: &ChoiceSegUnit, name: &str) -> (Option<bool>, String) {
    let element = find(ui, AccessibleRole::RadioButton, name);
    let said = element
        .accessible_description()
        .map_or_default(|text| text.to_string());
    (element.accessible_enabled(), said)
}

#[test]
fn one_segment_can_be_off_and_says_why() {
    const NAMES: [&str; 3] = ["Off", "From File", "Type"];
    const HINTS: [&str; 3] = ["No range.", "The range of the file.", "Type it."];
    const WHY: &str = "This design's file states no RI range.";
    on_ui_thread(|| {
        let (ui, calls) = unit();
        ui.set_labels(texts(&NAMES));
        ui.set_segment_hints(texts(&HINTS));
        ui.set_segment_reasons(texts(&["", WHY, ""]));
        pump(0);
        assert_eq!(read_segment(&ui, "Off"), (Some(true), HINTS[0].to_owned()));
        assert_eq!(read_segment(&ui, "From File"), (Some(false), WHY.to_owned()));
        assert_eq!(read_segment(&ui, "Type"), (Some(true), HINTS[2].to_owned()));

        segment(&ui, "From File");
        keys(&ui, "Space");
        find(&ui, AccessibleRole::RadioButton, "From File").invoke_accessible_default_action();
        pump(0);
        assert_eq!(calls.take(), Vec::<i32>::new());

        // Tab goes past the segment that is off.
        point_away(&ui);
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(calls.take(), [0]);
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(calls.take(), [2]);
        keys(&ui, "Tab");
        type_text(&ui, "7");
        pump(0);
        assert_eq!(value(&ui), "7");

        segment(&ui, "Type");
        assert_eq!(calls.take(), [2]);

        // A list shorter than the labels leaves the rest on.
        ui.set_segment_reasons(texts(&[]));
        pump(0);
        for name in NAMES {
            assert_eq!(read_segment(&ui, name).0, Some(true), "{name}");
        }

        ui.set_on(false);
        pump(0);
        for name in NAMES {
            assert_eq!(read_segment(&ui, name).0, Some(false), "{name}");
        }

        // Without segment hints a segment says the group's hint.
        ui.set_on(true);
        ui.set_segment_hints(texts(&[]));
        pump(0);
        for name in NAMES {
            assert_eq!(read_segment(&ui, name), (Some(true), HINT.to_owned()), "{name}");
        }
    });
}

#[test]
fn the_shared_buttons_carry_a_longer_spoken_name() {
    const LONG: &str = "Rename this saved lighting";
    on_ui_thread(|| {
        let ui = ChipToggleUnit::new().expect("the unit is built");
        let toggles = Calls::<()>::default();
        let sink = toggles.sink();
        ui.on_toggled(move || sink(()));
        let clicks = Calls::<()>::default();
        let sink = clicks.sink();
        ui.on_clicked(move || sink(()));
        ui.set_active(true);
        for (long, chip_name, plain_name) in [("", "Usable", "Rename"), (LONG, LONG, LONG)] {
            ui.set_reader_label(long.into());
            pump(600);
            let chip = find_id(&ui, "ChipToggleUnit::chip");
            let plain = find_id(&ui, "ChipToggleUnit::plain");
            assert_eq!(chip.accessible_label().as_deref(), Some(chip_name));
            assert_eq!(plain.accessible_label().as_deref(), Some(plain_name));
            assert_eq!(chip.accessible_checked(), Some(true));
            click(&chip);
            click(&plain);
            assert_eq!(toggles.take().len(), 1);
            assert_eq!(clicks.take().len(), 1);
        }
    });
}

/// The width and height of the part `id` of the unit.
fn part_size(ui: &ActionButtonUnit, id: &str) -> (f32, f32) {
    let size = find_id(ui, id).size();
    (size.width, size.height)
}

#[test]
fn an_action_button_shows_its_ring_around_a_primary_fill() {
    on_ui_thread(|| {
        for primary in [false, true] {
            let ui = ActionButtonUnit::new().expect("the unit is built");
            ui.set_primary(primary);
            pump(0);
            let surface = || part_size(&ui, "ActionButton::surface");
            let frame = || part_size(&ui, "ActionButton::frame");
            assert_eq!(surface(), (100.0, 30.0), "{primary} at rest");
            assert_eq!(frame(), (100.0, 30.0));
            keys(&ui, "Tab");
            pump(0);
            let held = if primary { (94.0, 24.0) } else { (100.0, 30.0) };
            assert_eq!(surface(), held, "{primary} with the keyboard");
            assert_eq!(frame(), (100.0, 30.0));
            ui.set_primary(false);
            pump(0);
            assert_eq!(surface(), (100.0, 30.0));
        }
    });
}

#[test]
fn a_button_reads_its_own_words_or_the_longer_ones() {
    on_ui_thread(|| {
        let ui = ActionButtonUnit::new().expect("the unit is built");
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        ui.on_clicked(move || sink(()));
        ui.set_hint("Runs it.".into());
        ui.set_reason("Not now.".into());
        pump(0);
        drop(find(&ui, AccessibleRole::Button, "Run"));
        ui.set_reader_label("Show the Tier for Reason 1".into());
        pump(0);
        let button = find(&ui, AccessibleRole::Button, "Show the Tier for Reason 1");
        for (on, expected) in [(true, 3), (false, 0)] {
            ui.set_on(on);
            pump(600);
            keys(&ui, "Tab");
            keys(&ui, "Space");
            click(&button);
            button.invoke_accessible_default_action();
            pump(0);
            assert_eq!(clicked.take().len(), expected, "on {on}");
        }
        assert_eq!(
            button.accessible_description().as_deref(),
            Some("Not now.")
        );

        let pill = SegmentPillUnit::new().expect("the unit is built");
        pump(0);
        drop(find(&pill, AccessibleRole::RadioButton, "\u{b1}1"));
        pill.set_reader_label("\u{b1}1, Tooth Offset".into());
        pump(0);
        drop(find(&pill, AccessibleRole::RadioButton, "\u{b1}1, Tooth Offset"));
    });
}

#[test]
fn the_mode_pills_are_a_group_of_two() {
    on_ui_thread(|| {
        let ui = SweepModePillsUnit::new().expect("the unit is built");
        let model = ui.global::<SweepModel>();
        let changed = Calls::<()>::default();
        let sink = changed.sink();
        model.on_mode_changed(move || sink(()));
        pump(0);
        let pill = |name: &str| find(&ui, AccessibleRole::RadioButton, name);
        click(&pill("Two Tiers"));
        pump(600);
        assert_eq!(model.get_mode(), 1);
        assert_eq!(changed.take().len(), 1);
        assert_eq!(pill("Two Tiers").accessible_checked(), Some(true));
        assert_eq!(pill("One Tier").accessible_checked(), Some(false));

        model.set_running(true);
        pump(600);
        for name in ["One Tier", "Two Tiers"] {
            assert_eq!(pill(name).accessible_enabled(), Some(false), "{name}");
        }
        click(&pill("One Tier"));
        keys(&ui, "Space");
        pump(0);
        assert_eq!(
            pill("One Tier").accessible_description().as_deref(),
            Some("Wait for the sweep to finish, or cancel it.")
        );
        assert_eq!(model.get_mode(), 1);
        assert_eq!(changed.take().len(), 0);
    });
}

const LABEL: &str = "Include Subfolders";

fn row(ui: &ToggleRowUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Checkbox, label)
}

#[test]
fn a_switch_row_tells_a_screen_reader_its_state() {
    on_ui_thread(|| {
        let ui = ToggleRowUnit::new().expect("the unit is built");
        let weak = ui.as_weak();
        ui.on_toggled(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_checked(!ui.get_checked());
            }
        });
        assert_eq!(row(&ui, LABEL).accessible_checkable(), Some(true));
        assert_eq!(row(&ui, LABEL).accessible_checked(), Some(false));
        click(&row(&ui, LABEL));
        assert_eq!(row(&ui, LABEL).accessible_checked(), Some(true));
        pump(600);
        click(&row(&ui, LABEL));
        assert_eq!(row(&ui, LABEL).accessible_checked(), Some(false));
        ui.set_note("(set this first)".into());
        pump(0);
        let noted = row(&ui, "Include Subfolders (set this first)");
        assert_eq!(
            noted.accessible_label().as_deref(),
            Some("Include Subfolders (set this first)")
        );
    });
}

/// Keys, a click and the accessible action, after a Tab.
fn every_input(ui: &ToggleRowUnit) {
    keys(ui, "Space");
    keys(ui, "Return");
    keys(ui, "A");
    pump(600);
    click(&row(ui, LABEL));
    row(ui, LABEL).invoke_accessible_default_action();
    pump(0);
}

#[test]
fn a_switch_row_is_flipped_by_every_input_only_while_it_is_on() {
    on_ui_thread(|| {
        let ui = ToggleRowUnit::new().expect("the unit is built");
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        ui.on_toggled(move || sink(()));
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "ToggleRowUnit::row"));
        every_input(&ui);
        assert_eq!(calls.take().len(), 4);
        let hint = "Also read the folders inside.";
        assert_eq!(
            row(&ui, LABEL).accessible_description().as_deref(),
            Some(hint)
        );

        ui.set_on(false);
        ui.set_reason("Pick a folder first.".into());
        pump(0);
        keys(&ui, "Tab");
        every_input(&ui);
        assert!(calls.take().is_empty(), "a greyed switch takes no input");
        assert_eq!(row(&ui, LABEL).accessible_enabled(), Some(false));
        assert_eq!(
            row(&ui, LABEL).accessible_description().as_deref(),
            Some("Pick a folder first.")
        );
        ui.set_reason("".into());
        pump(0);
        assert_eq!(
            row(&ui, LABEL).accessible_description().as_deref(),
            Some(hint)
        );
    });
}
