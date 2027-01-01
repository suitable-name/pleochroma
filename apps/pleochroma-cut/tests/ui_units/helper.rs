//! Exercises mock time, input, visible element queries and focus in the testing backend.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, HelperUnit, click, click_at, exists, find, find_id, focus_path,
    holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::ComponentHandle;

#[test]
fn each_test_has_its_own_window_and_its_own_time() {
    on_ui_thread(|| {
        let ui = HelperUnit::new().expect("the unit is built");
        for _ in 0..3 {
            pump(100);
        }
        assert_eq!(ui.get_ticks(), 3);
        on_ui_thread(|| {
            let ui = HelperUnit::new().expect("the inner unit is built");
            assert_eq!(ui.get_ticks(), 0);
            pump(100);
            assert_eq!(ui.get_ticks(), 1);
        });
        assert_eq!(ui.get_ticks(), 3);
    });
}

#[test]
fn a_failed_check_on_the_ui_thread_fails_the_test() {
    let panic = std::panic::catch_unwind(|| on_ui_thread(|| panic!("wanted")))
        .expect_err("the UI thread's panic reaches the caller");
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"wanted"));
    assert!(std::panic::catch_unwind(|| on_ui_thread(|| {})).is_ok());
}

#[test]
fn time_moves_only_when_it_is_pumped() {
    on_ui_thread(|| {
        let ui = HelperUnit::new().expect("the unit is built");
        for (elapsed, ticks) in [(0, 0), (99, 0), (1, 1), (350, 2)] {
            pump(elapsed);
            assert_eq!(ui.get_ticks(), ticks);
        }
        ui.set_given(5);
        assert_eq!(ui.get_seen(), 0);
        pump(0);
        assert_eq!(ui.get_seen(), 5);
        assert_eq!(ui.get_ticks(), 2);
    });
}

#[test]
fn keys_text_clicks_and_the_wheel_reach_the_unit() {
    on_ui_thread(|| {
        let ui = HelperUnit::new().expect("the unit is built");
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        ui.on_clicked(move || sink(()));
        let wheeled = Calls::<f32>::default();
        ui.on_wheeled(wheeled.sink());

        keys(&ui, "Tab");
        type_text(&ui, "6,5 aB");
        type_text(&ui, "");
        let field = find(&ui, AccessibleRole::TextInput, "Name");
        assert_eq!(field.accessible_value().as_deref(), Some("6,5 aB"));

        let area = find_id(&ui, "HelperUnit::area");
        click(&area);
        wheel(&area, -30.0);
        assert_eq!(clicked.take(), [()]);
        assert_eq!(wheeled.take(), [-30.0]);

        pump(600);
        click_at(&ui, 5.0, 105.0);
        assert_eq!(clicked.take(), [()]);
        pump(600);
        click_at(&ui, 105.0, 105.0);
        assert_eq!(clicked.take(), [] as [(); 0]);

        for (chord, expected) in [
            ("Hyper+X", "unknown modifier"),
            ("Ctrl+", "has no key"),
            ("Banana", "unknown key"),
        ] {
            let message = panic_text(|| keys(&ui, chord));
            assert!(message.contains(expected), "{chord}: {message}");
        }
    });
}

#[test]
fn the_focus_path_names_the_field_the_popup_entry_and_nothing() {
    on_ui_thread(|| {
        let ui = HelperUnit::new().expect("the unit is built");
        let ids = [
            "HelperUnit::name_field",
            "HelperUnit::name-field",
            "HelperUnit::spare",
            "HelperUnit::entry",
        ];
        let assert_focus = |expected| {
            let path = focus_path(&ui);
            assert_eq!(keyboard_is_held(&ui), expected != [false; 4], "{path:?}");
            assert_eq!(ids.map(|id| holds_focus(&ui, id)), expected, "{path:?}");
            path
        };

        assert_eq!(assert_focus([false; 4]), [] as [String; 0]);
        keys(&ui, "Tab");
        let path = assert_focus([true, true, false, false]);
        let input = path.iter().position(|name| name == "LineEditBase::text-input")
            .expect("the inner input is in the focus path");
        let field = path.iter().position(|name| name == "HelperUnit::name-field")
            .expect("the field is in the focus path");
        assert!(input < field, "{path:?}");
        keys(&ui, "Tab");
        assert_focus([false, false, true, false]);
        ui.set_spare_shown(false);
        pump(0);
        assert_eq!(assert_focus([false; 4]), [] as [String; 0]);
        ui.invoke_open_menu();
        pump(0);
        assert_focus([false, false, false, true]);
    });
}

#[test]
fn a_missing_control_is_named_with_its_neighbours() {
    // Keep the search diagnostic's exact spelling.
    const LABELLED: &str = concat!("label", "led");
    on_ui_thread(|| {
        let ui = HelperUnit::new().expect("the unit is built");
        assert!(exists(&ui, "Name"));
        assert!(!exists(&ui, "Surname"));
        let missing = panic_text(|| {
            let _ = find(&ui, AccessibleRole::TextInput, "Surname");
        });
        assert!(missing.contains(&format!(r#"{LABELLED} "Surname""#)), "{missing}");
        assert!(missing.contains(r#"similar labels: ["Name"]"#), "{missing}");
        let wrong_role = panic_text(|| {
            let _ = find(&ui, AccessibleRole::Button, "Name");
        });
        assert!(wrong_role.contains(&format!(r#"Button {LABELLED} "Name""#)), "{wrong_role}");
        let missing_id = panic_text(|| {
            let _ = find_id(&ui, "HelperUnit::nobody");
        });
        assert!(missing_id.contains(r#"no element with id "HelperUnit::nobody""#), "{missing_id}");
    });
}

#[test]
#[cfg(not(feature = "ui-harness"))]
fn a_window_without_element_names_says_so() {
    on_ui_thread(|| {
        let ui = pleochroma_cut::HelpWindow::new().expect("the window is built");
        let queries: [fn(&pleochroma_cut::HelpWindow); 5] = [
            |ui| { let _ = find(ui, AccessibleRole::Button, "Back"); },
            |ui| { let _ = find_id(ui, "HelpWindow::x"); },
            |ui| { let _ = exists(ui, "Back"); },
            |ui| { let _ = focus_path(ui); },
            |ui| { let _ = holds_focus(ui, "HelpWindow::x"); },
        ];
        for query in queries {
            let message = panic_text(|| query(&ui));
            assert!(message.contains("debug info"), "{message}");
        }
        let _ = keyboard_is_held(&ui);
        keys(&ui, "F5");
    });
}

#[test]
fn a_unit_test_has_no_event_loop() {
    on_ui_thread(|| {
        let ui = HelperUnit::new().expect("the unit is built");
        let invoked = slint::invoke_from_event_loop(|| panic!("ran"));
        let upgraded = ui.as_weak().upgrade_in_event_loop(|_| panic!("ran"));
        assert!(matches!(invoked, Err(slint::EventLoopError::NoEventLoopProvider)));
        assert!(matches!(upgraded, Err(slint::EventLoopError::NoEventLoopProvider)));
        pump(50);
    });
}

#[test]
fn calls_are_kept_in_order_and_taken_once() {
    struct NoDefault(u8);

    let calls = Calls::<NoDefault>::default();
    assert!(calls.take().is_empty());
    let a = calls.sink();
    let b = calls.sink();
    a(NoDefault(1));
    b(NoDefault(2));
    a(NoDefault(3));
    let values: Vec<_> = calls.take().into_iter().map(|NoDefault(value)| value).collect();
    assert_eq!(values, [1, 2, 3]);
    assert!(calls.take().is_empty());
}

#[test]
fn the_thread_of_a_test_keeps_its_name() {
    let (send, receive) = std::sync::mpsc::channel();
    let named = send.clone();
    std::thread::Builder::new()
        .name("outer".into())
        .spawn(move || {
            on_ui_thread(move || {
                named.send(std::thread::current().name().map(str::to_owned))
                    .expect("the receiver lives");
            });
        })
        .expect("a named thread")
        .join()
        .expect("the named thread completed");
    std::thread::spawn(move || {
        on_ui_thread(move || {
            send.send(std::thread::current().name().map(str::to_owned))
                .expect("the receiver lives");
        });
    })
    .join()
    .expect("the unnamed thread completed");
    assert_eq!(receive.recv().expect("the named thread sent its name").as_deref(), Some("outer"));
    assert_eq!(receive.recv().expect("the unnamed thread sent its name").as_deref(), Some("ui-unit"));
}

#[test]
fn a_unit_can_be_resized_and_measured() {
    on_ui_thread(|| {
        let ui = HelperUnit::new().expect("the unit is built");
        let assert_geometry = |id, x, y, width, height| {
            let control = find_id(&ui, id);
            assert_eq!(control.absolute_position(), slint::LogicalPosition::new(x, y));
            assert_eq!(control.size(), slint::LogicalSize::new(width, height));
        };
        pump(0);
        assert_geometry("HelperUnit::edge", 380.0, 0.0, 20.0, 10.0);
        assert_geometry("HelperUnit::area", 0.0, 100.0, 100.0, 100.0);
        pleochroma_cut_ui_units::resize!(ui, 200.0, 150.0);
        assert_geometry("HelperUnit::edge", 180.0, 0.0, 20.0, 10.0);
        assert_geometry("HelperUnit::area", 0.0, 100.0, 100.0, 100.0);

        let _ = find_id(&ui, "HelperUnit::spare");
        ui.set_spare_shown(false);
        pump(0);
        let message = panic_text(|| {
            let _ = find_id(&ui, "HelperUnit::spare");
        });
        assert!(message.contains("no element with id"), "{message}");
    });
}

/// The text of the panic that `body` ends with.
fn panic_text(body: impl FnOnce()) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body))
        .expect_err("the body panics");
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}
