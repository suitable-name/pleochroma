//! Focus traversal and actions on the shared buttons.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, KitButtonUnit, R3PartsUnit, ReachableUnit,
    ScrollFadeUnit, WideButtonUnit, click, exists, exists_id, find, find_id, focus_path,
    holds_focus, keys, on_ui_thread, pump,
};
use slint::SharedString;

/// The fade is as high as its look asks, shows its chevron only for a fade at the bottom that
/// is on, and lets every click through.
#[test]
fn the_kit_fade_shows_only_when_there_is_more() {
    on_ui_thread(|| {
        let ui = ScrollFadeUnit::new().expect("the unit is built");
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        ui.on_clicked(move || sink(()));
        for (active, chevron, top, height, mark) in [
            (true, false, false, 22.0, false),
            (true, true, false, 34.0, true),
            (false, true, false, 34.0, false),
            (true, true, true, 34.0, false),
        ] {
            ui.set_active(active);
            ui.set_chevron(chevron);
            ui.set_top(top);
            let fade = find_id(&ui, "ScrollFadeUnit::fade");
            let state = (active, chevron, top);
            assert!((fade.size().height - height).abs() < 0.5, "{state:?}");
            assert_eq!(exists_id(&ui, "ScrollFade::mark"), mark, "{state:?}");
            click(&fade);
            assert_eq!(clicked.take().len(), 1, "{state:?}");
            pump(600);
        }
    });
}

/// A button that is not reachable is passed by Tab and still takes a click.
#[test]
fn a_mouse_only_kit_button_is_passed_by_tab() {
    on_ui_thread(|| {
        let ui = ReachableUnit::new().expect("the unit is built");
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        ui.on_second_clicked(move || sink(()));
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "ReachableUnit::third"), "{:?}", focus_path(&ui));
        click(&find(&ui, AccessibleRole::Button, "Second"));
        assert_eq!(clicked.take().len(), 1);

        let ui = ReachableUnit::new().expect("the unit is built");
        ui.set_reachable(true);
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "ReachableUnit::second"), "{:?}", focus_path(&ui));
    });
}

/// Tab goes past a disabled button. Space and Return press the button that holds the keyboard.
#[test]
fn tab_skips_a_greyed_button_and_space_presses_the_focused_one() {
    on_ui_thread(|| {
        let ui = KitButtonUnit::new().expect("the unit is built");
        let pressed = Calls::default();
        ui.on_pressed(pressed.sink());
        ui.set_second_enabled(false);
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "KitButtonUnit::first"), "{:?}", focus_path(&ui));
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "KitButtonUnit::third"), "{:?}", focus_path(&ui));
        keys(&ui, "Space");
        assert_eq!(pressed.take(), ["Third"]);
        keys(&ui, "Shift+Tab");
        assert!(holds_focus(&ui, "KitButtonUnit::first"), "{:?}", focus_path(&ui));
        keys(&ui, "Return");
        assert_eq!(pressed.take(), ["First"]);
        keys(&ui, "A");
        assert!(pressed.take().is_empty(), "another key presses nothing");
    });
}

/// A button without a label of its own is announced by its text.
#[test]
fn a_button_speaks_its_text() {
    on_ui_thread(|| {
        let ui = KitButtonUnit::new().expect("the unit is built");
        let first = find(&ui, AccessibleRole::Button, "First");
        assert_eq!(first.accessible_label().as_deref(), Some("First"));
    });
}

/// A button disabled while it holds the keyboard takes no key, click or reader action.
#[test]
fn a_button_greyed_under_the_keyboard_is_not_pressed() {
    on_ui_thread(|| {
        let ui = KitButtonUnit::new().expect("the unit is built");
        let pressed = Calls::default();
        ui.on_pressed(pressed.sink());
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "KitButtonUnit::second"), "{:?}", focus_path(&ui));
        ui.set_second_enabled(false);
        let second = find(&ui, AccessibleRole::Button, "Second");
        assert_eq!(second.accessible_enabled(), Some(false));
        keys(&ui, "Space");
        keys(&ui, "Return");
        click(&second);
        second.invoke_accessible_default_action();
        assert_eq!(pressed.take(), [] as [slint::SharedString; 0]);
        ui.set_second_enabled(true);
        pump(600); // Two clicks within 500 ms are a double click.
        click(&second);
        second.invoke_accessible_default_action();
        assert_eq!(pressed.take(), ["Second", "Second"]);
    });
}

/// A limit above, at and below the width of the text shortens the button to it and no further;
/// without a limit it is as wide as its text.
#[test]
fn a_kit_button_keeps_to_its_greatest_width() {
    on_ui_thread(|| {
        let ui = WideButtonUnit::new().expect("the unit is built");
        let pressed = Calls::<()>::default();
        let sink = pressed.sink();
        ui.on_pressed(move || sink(()));
        let long = "x".repeat(90);
        // The words, the limit, then the width of the limited and of the free button.
        for (words, limit, width, free) in [
            ("Save", 200.0, 76.0, 76.0),
            ("Save", 76.0, 76.0, 76.0),
            ("Save", 75.0, 75.0, 76.0),
            (long.as_str(), 200.0, 200.0, 1194.0),
        ] {
            ui.set_words(words.into());
            ui.set_limit(limit);
            pump(600);
            let button = find_id(&ui, "WideButtonUnit::button");
            let unlimited = find_id(&ui, "WideButtonUnit::free");
            assert!((button.size().width - width).abs() < 0.5, "{words} {limit}: {:?}", button.size());
            assert!((unlimited.size().width - free).abs() < 0.5, "{words}: {:?}", unlimited.size());
            assert_eq!(button.accessible_label().as_deref(), Some(words));
            click(&button);
            assert_eq!(pressed.take().len(), 1, "{words} {limit}");
        }
    });
}

fn kit_parts(ui: &R3PartsUnit) -> [ElementHandle; 4] {
    [
        find(ui, AccessibleRole::RadioButton, "Quick"),
        find(ui, AccessibleRole::Button, "Explore Paths"),
        find(ui, AccessibleRole::Button, "Gallery"),
        find(ui, AccessibleRole::Button, "Open"),
    ]
}

fn kit_said(ui: &R3PartsUnit) -> [String; 4] {
    kit_parts(ui).map(|part| {
        part.accessible_description()
            .map_or_default(String::from)
    })
}

fn kit_click_all(ui: &R3PartsUnit) {
    for part in kit_parts(ui) {
        click(&part);
        pump(600);
    }
}

fn kit_taken(calls: &Calls<SharedString>) -> Vec<String> {
    calls.take().into_iter().map(String::from).collect()
}

#[test]
fn the_round_3c_controls_say_why_they_are_grey() {
    on_ui_thread(|| {
        let ui = R3PartsUnit::new().expect("the unit is built");
        let calls = Calls::<SharedString>::default();
        ui.on_pressed(calls.sink());
        ui.set_hint("Does it.".into());
        ui.set_reason("Not now.".into());
        pump(0);
        assert_eq!(kit_parts(&ui).map(|part| part.accessible_enabled()), [Some(true); 4]);
        assert_eq!(
            kit_said(&ui),
            ["About 50 designs. Does it.", "Does it.", "Does it.", "Does it."]
        );
        kit_click_all(&ui);
        assert!(holds_focus(&ui, "R3PartsUnit::tile"));
        assert_eq!(kit_taken(&calls), ["tile", "wide", "link", "button"]);

        ui.invoke_take_wide();
        for key in ["Space", "Return", "A", "Tab", "Space", "Tab", "Return"] {
            keys(&ui, key);
        }
        for _ in 0..3 {
            keys(&ui, "Shift+Tab");
        }
        keys(&ui, "Space");
        assert_eq!(kit_taken(&calls), ["wide", "wide", "link", "button", "tile"]);

        for part in kit_parts(&ui) {
            part.invoke_accessible_default_action();
        }
        assert_eq!(kit_taken(&calls), ["tile", "wide", "link", "button"]);

        ui.set_on(false);
        pump(0);
        assert_eq!(kit_parts(&ui).map(|part| part.accessible_enabled()), [Some(false); 4]);
        assert_eq!(
            kit_said(&ui),
            ["About 50 designs. Not now.", "Not now.", "Not now.", "Not now."]
        );
        kit_click_all(&ui);
        for part in kit_parts(&ui) {
            part.invoke_accessible_default_action();
        }
        assert_eq!(kit_taken(&calls), [] as [String; 0]);

        let fresh = R3PartsUnit::new().expect("the unit is built");
        fresh.set_on(false);
        pump(0);
        keys(&fresh, "Tab");
        assert!(holds_focus(&fresh, "R3PartsUnit::next"));

        ui.set_reason("".into());
        pump(0);
        assert_eq!(
            kit_said(&ui),
            ["About 50 designs. Does it.", "Does it.", "Does it.", "Does it."]
        );
        ui.set_on(true);
        ui.set_hint("".into());
        pump(0);
        assert_eq!(kit_said(&ui), ["About 50 designs", "", "", ""]);
    });
}

#[test]
fn a_tile_is_one_element_wherever_it_stands() {
    on_ui_thread(|| {
        let ui = R3PartsUnit::new().expect("the unit is built");
        for detail in ["About 50 designs", ""] {
            ui.set_tile_detail(detail.into());
            pump(0);
            assert_eq!(
                ElementHandle::find_by_accessible_label(&ui, "Quick").count(),
                1,
                "{detail:?}"
            );
            assert!(!exists(&ui, "About 50 designs"), "{detail:?}");
        }
    });
}
