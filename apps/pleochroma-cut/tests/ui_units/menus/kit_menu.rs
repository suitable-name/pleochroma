//! The kit's menu, popover and floating panel, and the rule that places a popup.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, FloatPanelUnit, KeyboardHolder, KeyboardModel,
    KitMenuUnit, KitPopoverUnit, PopupPlace, click, click_at, close_popups, exists, find, find_id, focus_path,
    holds_focus, keyboard_is_held, keys, on_ui_thread, pump, wheel,
};
use slint::{ComponentHandle, SharedString, platform::Key};

use crate::{keyboard_step::answer_steps, wrapping::wraps_at_words};

/// A menu unit whose keyboard steps as in the app, and what its entries logged.
fn menu_unit() -> (KitMenuUnit, Calls<SharedString>) {
    let ui = KitMenuUnit::new().expect("the unit is built");
    answer_steps(&ui);
    let chosen = Calls::default();
    ui.on_chosen(chosen.sink());
    (ui, chosen)
}

/// Opens a popup from the keyboard, so that its opener is what gets the keyboard back.
fn open_from<C: ComponentHandle>(ui: &C, opener: &str) {
    for _ in 0..8 {
        if holds_focus(ui, opener) {
            break;
        }
        keys(ui, "Tab");
    }
    assert!(holds_focus(ui, opener), "{:?}", focus_path(ui));
    keys(ui, "Space");
    pump(0);
}

fn open_menu(ui: &KitMenuUnit) {
    open_from(ui, "KitMenuUnit::opener");
    assert!(exists(ui, "Two"), "the menu is open");
}

fn entry(ui: &KitMenuUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

fn described(ui: &KitMenuUnit, label: &str) -> String {
    entry(ui, label)
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

#[test]
fn arrows_walk_the_menu_and_skip_a_disabled_entry() {
    on_ui_thread(|| {
        let (ui, chosen) = menu_unit();
        open_menu(&ui);
        let at = |id: &str, after: &str| {
            assert!(holds_focus(&ui, id), "{after}: {:?}", focus_path(&ui));
        };
        at("KitMenuUnit::one", "opening");
        for (key, id) in [
            ("Down", "KitMenuUnit::three_entry"),
            ("Down", "KitMenuUnit::one"),
            ("Up", "KitMenuUnit::three_entry"),
            ("End", "KitMenuUnit::three_entry"),
            ("Home", "KitMenuUnit::one"),
            ("Up", "KitMenuUnit::three_entry"),
        ] {
            keys(&ui, key);
            at(id, key);
        }
        for key in ["x", "Ctrl+S"] {
            keys(&ui, key);
            at("KitMenuUnit::three_entry", key);
            assert!(exists(&ui, "One"), "{key}");
        }
        assert_eq!(chosen.take(), [] as [slint::SharedString; 0]);

        for (number, key) in ["Tab", "Escape", "Shift+Tab"].into_iter().enumerate() {
            if number > 0 {
                open_menu(&ui);
            }
            keys(&ui, key);
            pump(0);
            assert!(!exists(&ui, "One"), "{key}");
            assert!(holds_focus(&ui, "KitMenuUnit::opener"), "{key}: {:?}", focus_path(&ui));
        }

        let (ui, _) = menu_unit();
        ui.set_only_two(true);
        open_menu(&ui);
        keys(&ui, "Down");
        assert!(holds_focus(&ui, "KitMenuUnit::list"), "{:?}", focus_path(&ui));
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, "Two"));
        assert!(holds_focus(&ui, "KitMenuUnit::opener"));
    });
}

/// What the app does to a window it hides and keeps: its open menu closes, nothing is chosen,
/// and the opener has the keyboard again.
#[test]
fn closing_the_popups_of_a_window_closes_its_menu() {
    on_ui_thread(|| {
        let (ui, chosen) = menu_unit();
        open_menu(&ui);
        close_popups(&ui);
        pump(0);
        assert!(!exists(&ui, "One"));
        assert!(holds_focus(&ui, "KitMenuUnit::opener"), "{:?}", focus_path(&ui));
        assert_eq!(chosen.take(), [] as [slint::SharedString; 0]);
    });
}

#[test]
fn a_press_outside_closes_and_is_swallowed() {
    on_ui_thread(|| {
        let (ui, chosen) = menu_unit();
        let wheeled = Calls::<()>::default();
        let sink = wheeled.sink();
        ui.on_wheeled(move || sink(()));

        open_menu(&ui);
        click(&find(&ui, AccessibleRole::Button, "Under"));
        assert!(!exists(&ui, "One"), "the menu is closed");
        assert!(chosen.take().is_empty(), "the closing press reached a control");

        pump(600);
        open_menu(&ui);
        click_at(&ui, 3.0, 43.0);
        pump(600);
        click(&find_id(&ui, "KitMenuUnit::divider"));
        assert!(exists(&ui, "One"), "the menu stays");
        assert_eq!(chosen.take(), [] as [slint::SharedString; 0]);

        wheel(&entry(&ui, "One"), -60.0);
        assert!(wheeled.take().is_empty(), "the wheel passed the menu");
    });
}

#[test]
fn an_entry_acts_once_says_why_not_and_stays_when_told() {
    on_ui_thread(|| {
        for way in ["click", "Space", "Return", "action"] {
            let (ui, _) = menu_unit();
            let log = Calls::<(SharedString, bool)>::default();
            let sink = log.sink();
            let weak = ui.as_weak();
            ui.on_chosen(move |name| {
                let open = weak.upgrade().is_some_and(|ui| exists(&ui, "One"));
                sink((name, open));
            });
            open_menu(&ui);
            match way {
                "click" => click(&entry(&ui, "One")),
                "action" => entry(&ui, "One").invoke_accessible_default_action(),
                key => keys(&ui, key),
            }
            pump(0);
            assert_eq!(log.take(), [(SharedString::from("one"), false)], "{way}");
        }

        // The one entry is off: the keyboard rests on the menu itself.
        let (ui, chosen) = menu_unit();
        ui.set_only_two(true);
        open_menu(&ui);
        assert_eq!(entry(&ui, "Two").accessible_enabled(), Some(false));
        assert_eq!(described(&ui, "Two"), "Open a design first.");
        click(&entry(&ui, "Two"));
        keys(&ui, "Space");
        keys(&ui, "Return");
        entry(&ui, "Two").invoke_accessible_default_action();
        pump(0);
        assert_eq!(chosen.take(), [] as [slint::SharedString; 0]);
        ui.set_two_on(true);
        pump(0);
        assert_eq!(described(&ui, "Two"), "Does two.");

        the_texts_checks_and_heights_of_an_entry();
    });
}

/// Run on the thread of its caller.
fn the_texts_checks_and_heights_of_an_entry() {
    let (ui, chosen) = menu_unit();
    ui.set_detail("Shows more.".into());
    ui.set_labelled(true);
    open_menu(&ui);
    assert_eq!(described(&ui, "Five"), "Shows more.");
    assert!(exists(&ui, "The sixth entry"));
    assert!(!exists(&ui, "Six"));
    assert_ne!(entry(&ui, "One").accessible_checked(), Some(true));
    assert_eq!(entry(&ui, "Three").accessible_checked(), Some(false));
    ui.set_three(true);
    pump(0);
    assert_eq!(entry(&ui, "Three").accessible_checked(), Some(true));
    assert!((entry(&ui, "One").size().height - 30.0).abs() < 0.5);
    assert!(entry(&ui, "Five").size().height >= 43.5);

    ui.set_detail(["Shows more."; 4].join("\n").into());
    pump(0);
    assert!(entry(&ui, "Five").size().height > 44.5, "the entry holds its whole detail");
    let menu = "../../crates/pleochroma-ui-kit/ui/components/kit/menu.slint";
    assert!(wraps_at_words(menu, "detail_text"));

    click(&entry(&ui, "Three"));
    assert_eq!(chosen.take(), [SharedString::from("three")]);
    assert!(exists(&ui, "Three"), "the menu stays");
}

#[test]
fn a_popover_closes_with_escape_and_keeps_tab_inside() {
    on_ui_thread(|| {
        let ui = KitPopoverUnit::new().expect("the unit is built");
        open_from(&ui, "KitPopoverUnit::opener");
        let on_surface = |ui: &KitPopoverUnit| {
            holds_focus(ui, "KitPopoverUnit::popover")
                && !holds_focus(ui, "KitPopoverUnit::first")
                && !holds_focus(ui, "KitPopoverUnit::second")
        };
        assert!(on_surface(&ui), "{:?}", focus_path(&ui));
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "KitPopoverUnit::first"), "{:?}", focus_path(&ui));
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "KitPopoverUnit::second"), "{:?}", focus_path(&ui));
        keys(&ui, "Tab");
        assert!(on_surface(&ui), "{:?}", focus_path(&ui));
        keys(&ui, "x");
        assert!(on_surface(&ui), "{:?}", focus_path(&ui));
        assert!(exists(&ui, "First"));

        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, "First"));
        assert!(holds_focus(&ui, "KitPopoverUnit::opener"));

        open_from(&ui, "KitPopoverUnit::opener");
        assert!(exists(&ui, "First"));
        click_at(&ui, 350.0, 350.0);
        assert!(!exists(&ui, "First"));
        assert!(holds_focus(&ui, "KitPopoverUnit::opener"));
    });
}

/// The open panel, what reached the window's keys, the presses on the stone and the closings.
fn panel_unit() -> (FloatPanelUnit, Calls<SharedString>, Calls<()>, Calls<()>) {
    let ui = FloatPanelUnit::new().expect("the unit is built");
    crate::holder::answer_holder!(&ui);
    let window_keys = Calls::default();
    ui.on_window_key(window_keys.sink());
    let pressed = Calls::<()>::default();
    let sink = pressed.sink();
    ui.on_stone_clicked(move || sink(()));
    let closed = Calls::<()>::default();
    let sink = closed.sink();
    ui.on_closed(move || sink(()));
    ui.set_open(true);
    assert!(exists(&ui, "Builder"));
    pump(0);
    (ui, window_keys, pressed, closed)
}

#[test]
fn a_floating_panel_keeps_escape_and_lets_every_other_key_through() {
    on_ui_thread(|| {
        let escape = SharedString::from(Key::Escape);

        let (ui, window_keys, _, closed) = panel_unit();
        assert!(holds_focus(&ui, "FloatPanelUnit::panel"), "{:?}", focus_path(&ui));
        keys(&ui, "Ctrl+Z");
        assert!(window_keys.take().contains(&"z".into()));
        keys(&ui, "Escape");
        assert_eq!(closed.take().len(), 1);
        assert!(!window_keys.take().contains(&escape));

        let (ui, window_keys, _, closed) = panel_unit();
        for _ in 0..4 {
            if holds_focus(&ui, "FloatPanelUnit::spare") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, "FloatPanelUnit::spare"), "{:?}", focus_path(&ui));
        pump(100);
        ui.set_button_there(false);
        pump(0);
        assert!(!exists(&ui, "Spare"));
        assert!(!keyboard_is_held(&ui));
        pump(100);
        pump(0);
        assert!(holds_focus(&ui, "FloatPanelUnit::panel"), "{:?}", focus_path(&ui));
        window_keys.clear();
        // Only the panel keeps Escape: had the base the keyboard, it would have logged it.
        keys(&ui, "Escape");
        assert_eq!(closed.take().len(), 1);
        assert!(!window_keys.take().contains(&escape));

        let (ui, _, pressed, _) = panel_unit();
        click_at(&ui, 100.0, 300.0);
        assert_eq!(pressed.take().len(), 1, "beside the panel");
        pump(600);
        click_at(&ui, 450.0, 230.0);
        assert!(pressed.take().is_empty(), "on the panel");
    });
}

fn same(found: f32, expected: f32) -> bool {
    (found - expected).abs() < 0.01
}

#[test]
fn a_menu_finds_room_above_or_below_its_button() {
    on_ui_thread(|| {
        let (ui, chosen) = menu_unit();
        let place = ui.global::<PopupPlace>();
        place.set_window_height(400.0);
        for (top, height, expected) in [
            (0.0, 100.0, 34.0),
            (266.0, 100.0, 34.0),
            (270.0, 100.0, -104.0),
            (350.0, 100.0, -104.0),
            (200.0, 390.0, 34.0),
            (300.0, 296.0, -300.0),
            (299.0, 296.0, 34.0),
        ] {
            let found = place.invoke_offset_y(top, 30.0, height, 4.0);
            assert!(same(found, expected), "offset_y at {top}, {height}: {found}");
        }
        for (top, content, expected) in [
            (0.0, 100.0, 100.0),
            (0.0, 500.0, 358.0),
            (350.0, 500.0, 338.0),
            (190.0, 500.0, 178.0),
            (190.0, 60.0, 60.0),
        ] {
            let found = place.invoke_fit_height(top, 30.0, content, 4.0);
            assert!(same(found, expected), "fit_height at {top}, {content}: {found}");
        }
        place.set_window_height(200.0);
        assert!(same(place.invoke_fit_height(90.0, 30.0, 500.0, 4.0), 120.0));
        assert!(same(place.invoke_fit_height(90.0, 30.0, 100.0, 4.0), 100.0));

        // Twenty entries in a popup of 200 px: the menu scrolls to where the keyboard is.
        ui.set_extra(17);
        ui.set_menu_room(200.0);
        open_menu(&ui);
        keys(&ui, "End");
        pump(500);
        let last = entry(&ui, "Extra 16");
        let lower = last.absolute_position().y + last.size().height;
        assert!(lower <= 240.5, "the last entry ends at {lower}");
        keys(&ui, "Return");
        assert_eq!(chosen.take(), [SharedString::from("extra 16")]);
    });
}
