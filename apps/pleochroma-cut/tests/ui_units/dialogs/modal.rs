use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, KeyboardHolder, KeyboardModel, ModalScopeUnit,
    QuestionUnit, click, click_at, element_holds_keyboard, exists, find, find_id, focus_path,
    holds_focus, keyboard_is_held, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, LogicalPosition, SharedString, platform::WindowEvent};
use std::collections::BTreeSet;

fn modal_stop(ui: &ModalScopeUnit) -> &'static str {
    ["first", "name-field", "last", "inner-field", "inner", "behind", "dialog", "base"]
        .into_iter()
        .find(|name| holds_focus(ui, &format!("ModalScopeUnit::{name}")))
        .unwrap_or("nobody")
}

fn assert_stop(ui: &ModalScopeUnit, expected: &str) {
    assert_eq!(modal_stop(ui), expected, "{:?}", focus_path(ui));
}

fn at_field(ui: &ModalScopeUnit) {
    keys(ui, "Tab");
    assert_stop(ui, "first");
    keys(ui, "Tab");
    assert_stop(ui, "name-field");
}

fn open_modal(ui: &ModalScopeUnit) {
    ui.set_open(true);
    pump(0);
}

#[test]
fn tab_makes_a_round_through_the_card_and_the_dialog() {
    on_ui_thread(|| {
        let ui = ModalScopeUnit::new().expect("the unit is built");
        let window_keys = Calls::default();
        ui.on_window_key(window_keys.sink());
        open_modal(&ui);
        assert_stop(&ui, "dialog");

        for (key, stops) in [
            ("Tab", ["first", "name-field", "last", "dialog", "first"]),
            ("Shift+Tab", ["dialog", "last", "name-field", "first", "dialog"]),
            ("Backtab", ["last", "name-field", "first", "dialog", "last"]),
        ] {
            for stop in stops {
                keys(&ui, key);
                assert_stop(&ui, stop);
            }
        }

        ui.set_controls(false);
        pump(0);
        ui.set_open(false);
        pump(0);
        open_modal(&ui);
        for key in ["Tab", "Shift+Tab"] {
            keys(&ui, key);
            assert_stop(&ui, "dialog");
        }
        assert_eq!(window_keys.take(), [] as [slint::SharedString; 0]);
    });
}

fn wheel_at(ui: &ModalScopeUnit, x: f32, y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(x, y),
        delta_x: 0.0,
        delta_y: -40.0,
    });
    pump(0);
}

#[test]
fn a_dialog_closes_and_shields_as_it_was_told() {
    on_ui_thread(|| {
        let ui = ModalScopeUnit::new().expect("the unit is built");
        let dismissals = Calls::default();
        let count = dismissals.sink();
        let weak = ui.as_weak();
        ui.on_dismissed(move || {
            count(());
            if let Some(ui) = weak.upgrade() {
                ui.set_open(false);
            }
        });
        let wheel = Calls::default();
        let scrolled = wheel.sink();
        ui.on_under_wheel(move || scrolled(()));
        let behind = Calls::default();
        let pressed = behind.sink();
        ui.on_behind_pressed(move || pressed(()));
        let other = Calls::default();
        let other_key = other.sink();
        ui.on_other(move |key, control| other_key((key, control)));
        let window_keys = Calls::default();
        ui.on_window_key(window_keys.sink());

        for (dismissable, closes_outside, by_escape, by_click) in [
            (true, true, 1, 1),
            (true, false, 1, 0),
            (false, true, 0, 0),
            (false, false, 0, 0),
        ] {
            ui.set_dismissable(dismissable);
            ui.set_closes_outside(closes_outside);
            open_modal(&ui);
            keys(&ui, "Escape");
            assert_eq!(dismissals.take().len(), by_escape);
            open_modal(&ui);
            click_at(&ui, 20.0, 380.0);
            assert_eq!(dismissals.take().len(), by_click);
        }

        ui.set_dismissable(true);
        ui.set_closes_outside(true);
        open_modal(&ui);
        click_at(&ui, 5.0, 5.0);
        assert_eq!(dismissals.take(), [()]);
        open_modal(&ui);
        click_at(&ui, 300.0, 290.0);
        assert_eq!(dismissals.take(), [] as [(); 0]);
        wheel_at(&ui, 300.0, 290.0);
        wheel_at(&ui, 20.0, 380.0);
        assert_eq!(wheel.take(), [] as [(); 0]);
        assert_eq!(behind.take(), [] as [(); 0]);

        keys(&ui, "x");
        keys(&ui, "Ctrl+s");
        assert_eq!(other.take(), [
            (SharedString::from("x"), false),
            (SharedString::from(slint::platform::Key::Control), true),
            (SharedString::from("s"), true),
        ]);
        let model = ui.global::<KeyboardModel>();
        let aside = model.get_aside_call();
        keys(&ui, "F6");
        assert_eq!(model.get_aside_call(), aside + 1);
        assert_eq!(other.take(), [] as [(slint::SharedString, bool); 0]);
        assert_eq!(window_keys.take(), [] as [slint::SharedString; 0]);
    });
}

#[test]
fn a_dialog_can_leave_opening_focus_to_a_field_and_reject_keys_when_disabled() {
    on_ui_thread(|| {
        let ui = ModalScopeUnit::new().expect("the unit is built");
        ui.set_focus_on_open(false);
        open_modal(&ui);
        assert!(!keyboard_is_held(&ui));

        let ui = ModalScopeUnit::new().expect("the unit is built");
        let dismissed = Calls::default();
        let count = dismissed.sink();
        ui.on_dismissed(move || count(()));
        let window_keys = Calls::default();
        ui.on_window_key(window_keys.sink());
        open_modal(&ui);
        ui.set_enabled(false);
        keys(&ui, "Escape");
        assert_eq!(dismissed.take(), [] as [(); 0]);
        assert_eq!(window_keys.take(), [SharedString::from(slint::platform::Key::Escape)]);
    });
}

fn enter_unit(multiline: bool) -> (ModalScopeUnit, Calls<&'static str>) {
    let ui = ModalScopeUnit::new().expect("the unit is built");
    let calls = Calls::default();
    let accepted = calls.sink();
    ui.on_field_accepted(move || accepted("accepted"));
    let confirmed = calls.sink();
    ui.on_confirmed(move || confirmed("confirmed"));
    let pressed = calls.sink();
    ui.on_first_pressed(move || pressed("first"));
    let inner = calls.sink();
    ui.on_inner_confirmed(move || inner("inner"));

    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        let Some(ui) = weak.upgrade() else {
            return KeyboardHolder::Control;
        };
        if multiline {
            KeyboardHolder::Text
        } else if matches!(modal_stop(&ui), "name-field" | "inner-field") {
            KeyboardHolder::Line
        } else if keyboard_is_held(&ui) {
            KeyboardHolder::Control
        } else {
            KeyboardHolder::Nothing
        }
    });
    (ui, calls)
}

#[test]
fn enter_confirms_once_and_only_when_it_may() {
    on_ui_thread(|| {
        for can_confirm in [true, false] {
            let (ui, calls) = enter_unit(false);
            ui.set_can_confirm(can_confirm);
            open_modal(&ui);
            keys(&ui, "Return");
            let expected: &[_] = if can_confirm { &["confirmed"] } else { &[] };
            assert_eq!(calls.take(), expected);

            let (ui, calls) = enter_unit(false);
            ui.set_can_confirm(can_confirm);
            open_modal(&ui);
            at_field(&ui);
            keys(&ui, "Return");
            let expected: &[_] = if can_confirm { &["accepted", "confirmed"] } else { &["accepted"] };
            assert_eq!(calls.take(), expected);
        }

        let (ui, calls) = enter_unit(false);
        ui.set_can_confirm(true);
        ui.set_takes_enter(true);
        open_modal(&ui);
        at_field(&ui);
        keys(&ui, "Return");
        assert_eq!(calls.take(), ["accepted"]);
        ui.set_takes_enter(false);
        keys(&ui, "Return");
        assert_eq!(calls.take(), ["accepted", "confirmed"]);

        let (ui, calls) = enter_unit(false);
        ui.set_can_confirm(true);
        open_modal(&ui);
        keys(&ui, "Tab");
        assert_stop(&ui, "first");
        keys(&ui, "Return");
        assert_eq!(calls.take(), ["first"]);

        let (ui, calls) = enter_unit(false);
        ui.set_can_confirm(true);
        ui.set_inner_can_confirm(true);
        open_modal(&ui);
        ui.set_inner_open(true);
        pump(0);
        keys(&ui, "Tab");
        assert_stop(&ui, "inner-field");
        keys(&ui, "Return");
        assert_eq!(calls.take(), ["inner"]);

        let (ui, calls) = enter_unit(true);
        ui.set_can_confirm(true);
        open_modal(&ui);
        at_field(&ui);
        keys(&ui, "Return");
        assert_eq!(calls.take(), ["accepted"]);
    });
}

fn question_stop(ui: &QuestionUnit) -> &'static str {
    ["question", "window-question", "dialog", "base"]
        .into_iter()
        .find(|name| holds_focus(ui, &format!("QuestionUnit::{name}")))
        .unwrap_or("nobody")
}

fn question_unit(primary: &str, may_cancel: bool) -> (QuestionUnit, Calls<&'static str>) {
    let ui = QuestionUnit::new().expect("the unit is built");
    let log = Calls::default();
    let cancelled = log.sink();
    ui.on_cancelled(move || cancelled("cancelled"));
    let dismissed = log.sink();
    ui.on_dialog_dismissed(move || dismissed("dismissed"));
    let answered = log.sink();
    ui.on_answered(move || answered("answered"));
    crate::holder::answer_holder!(&ui);
    ui.set_primary(primary.into());
    ui.set_may_cancel(may_cancel);
    ui.set_dialog_open(true);
    pump(0);
    ui.set_question_open(true);
    pump(0);
    (ui, log)
}

/// The accessible label of the question's close button.
const CLOSE: &str = "Close this question and change nothing";

/// The button of the question that holds the keyboard.
fn held_button(ui: &QuestionUnit) -> Option<&'static str> {
    ["Save", "Discard", "Delete", "Cancel", CLOSE]
        .into_iter()
        .find(|&label| {
            ElementHandle::find_by_accessible_label(ui, label)
                .any(|button| element_holds_keyboard(ui, &button))
        })
}

/// An open question with every button, the answers it gives and the keys that get past it.
fn full_question(
    primary: &str,
    may_cancel: bool,
) -> (QuestionUnit, Calls<SharedString>, Calls<SharedString>) {
    let ui = QuestionUnit::new().expect("the unit is built");
    crate::holder::answer_holder!(&ui);
    let picked = Calls::<SharedString>::default();
    ui.on_picked(picked.sink());
    let behind = Calls::<SharedString>::default();
    ui.on_behind_key(behind.sink());
    ui.set_primary(primary.into());
    ui.set_secondary("Discard".into());
    ui.set_tertiary("Delete".into());
    ui.set_may_cancel(may_cancel);
    ui.set_dialog_open(true);
    pump(0);
    ui.set_question_open(true);
    pump(0);
    (ui, picked, behind)
}

#[test]
fn tab_stays_in_a_question_that_must_be_answered() {
    on_ui_thread(|| {
        let (ui, picked, behind) = full_question("Save", true);
        for key in ["Tab", "Shift+Tab", "Backtab"] {
            let mut seen = BTreeSet::new();
            for _ in 0..12 {
                keys(&ui, key);
                assert!(
                    holds_focus(&ui, "QuestionUnit::question"),
                    "{key}: {:?}",
                    focus_path(&ui)
                );
                seen.extend(held_button(&ui));
            }
            assert_eq!(
                seen,
                BTreeSet::from(["Save", "Discard", "Delete", "Cancel", CLOSE]),
                "{key}"
            );
        }
        assert_eq!(picked.take(), [] as [SharedString; 0]);
        assert_eq!(behind.take(), [] as [SharedString; 0]);

        for (may_cancel, primary, key, expected) in [
            (true, "Save", "Escape", &["cancel"][..]),
            (true, "Save", "Return", &["primary"][..]),
            (true, "", "Return", &[][..]),
            (false, "Save", "Escape", &[][..]),
            (true, "Save", "Ctrl+Z", &[][..]),
            (false, "Save", "Ctrl+Z", &[][..]),
        ] {
            let (ui, picked, behind) = full_question(primary, may_cancel);
            keys(&ui, key);
            assert_eq!(picked.take(), expected, "{primary:?} {key}");
            if expected.is_empty() {
                assert!(holds_focus(&ui, "QuestionUnit::question"), "{key}");
            }
            if key == "Ctrl+Z" {
                assert_eq!(behind.take(), [] as [SharedString; 0]);
            }
        }

        for (may_cancel, expected) in [(true, &["cancel"][..]), (false, &[][..])] {
            let (ui, picked, _) = full_question("Save", may_cancel);
            click_at(&ui, 20.0, 380.0);
            assert_eq!(picked.take(), expected);
            if !may_cancel {
                assert!(!exists(&ui, "Cancel"));
                assert!(!exists(&ui, CLOSE));
            }
        }

        // An empty label takes its button away.
        let (ui, _, _) = full_question("", true);
        ui.set_secondary("".into());
        ui.set_tertiary("".into());
        pump(0);
        for label in ["Save", "Discard", "Delete"] {
            assert!(!exists(&ui, label), "{label}");
        }
        assert!(exists(&ui, "Cancel"));

        for (label, expected) in [
            ("Save", "primary"),
            ("Discard", "secondary"),
            ("Delete", "tertiary"),
            ("Cancel", "cancel"),
        ] {
            let (ui, picked, _) = full_question("Save", true);
            click(&find(&ui, AccessibleRole::Button, label));
            assert_eq!(picked.take(), [expected]);
        }
    });
}

/// With no primary label Enter does nothing; the named buttons and Escape answer.
#[test]
fn the_question_card_offers_what_rust_names() {
    on_ui_thread(|| {
        let delete_only = || {
            let (ui, picked, _) = full_question("", true);
            ui.set_secondary("Delete".into());
            ui.set_tertiary("".into());
            pump(0);
            (ui, picked)
        };
        let (ui, picked) = delete_only();
        keys(&ui, "Return");
        assert_eq!(picked.take(), [] as [SharedString; 0]);
        click(&find(&ui, AccessibleRole::Button, "Delete"));
        assert_eq!(picked.take(), ["secondary"]);

        let (ui, picked) = delete_only();
        keys(&ui, "Escape");
        assert_eq!(picked.take(), ["cancel"]);

        let (ui, picked, _) = full_question("Save", true);
        keys(&ui, "Return");
        assert_eq!(picked.take(), ["primary"]);
    });
}

/// The elements of the unit that say what the close button and Cancel say.
fn closing_controls(ui: &QuestionUnit) -> Vec<ElementHandle> {
    find_id(ui, "QuestionUnit::base")
        .query_descendants()
        .match_predicate(|element| {
            element
                .accessible_description()
                .is_some_and(|text| text.starts_with(CLOSE))
        })
        .find_all()
}

/// The close button, told from Cancel by its description, which has no full stop.
fn close_button(ui: &QuestionUnit) -> ElementHandle {
    closing_controls(ui)
        .into_iter()
        .find(|control| control.accessible_description().as_deref() == Some(CLOSE))
        .expect("the close button")
}

/// One way to dismiss a question.
type Dismiss = fn(&QuestionUnit);

#[test]
fn a_question_without_a_dismissal_has_two_ways_out() {
    on_ui_thread(|| {
        let (ui, log) = question_unit("Clear", false);
        keys(&ui, "Escape");
        click_at(&ui, 20.0, 380.0);
        assert_eq!(log.take(), [] as [&str; 0]);
        assert!(!exists(&ui, "Cancel"));
        assert_eq!(closing_controls(&ui).len(), 0);
        assert!(ui.get_question_open());
        assert!(exists(&ui, "Clear"));

        let (ui, log) = question_unit("Clear", false);
        keys(&ui, "Return");
        assert_eq!(log.take(), ["answered"]);

        let (ui, log) = question_unit("Clear", false);
        click(&find(&ui, AccessibleRole::Button, "Keep"));
        pump(100);
        assert!(!ui.get_question_open());
        assert!(!exists(&ui, "Clear"));
        assert_eq!(log.take(), [] as [&str; 0]);

        let dismissals: [(&str, Dismiss); 4] = [
            ("Escape", |ui| keys(ui, "Escape")),
            ("beside the card", |ui| click_at(ui, 20.0, 380.0)),
            ("Cancel", |ui| {
                click(&find(ui, AccessibleRole::Button, "Cancel"));
            }),
            ("close button", |ui| click(&close_button(ui))),
        ];
        for (gesture, dismiss) in dismissals {
            let (ui, log) = question_unit("Clear", true);
            assert!(!closing_controls(&ui).is_empty(), "{gesture}");
            dismiss(&ui);
            assert_eq!(log.take(), ["cancelled"], "{gesture}");
        }
    });
}

#[test]
fn a_question_gives_the_keyboard_back_to_its_dialog() {
    on_ui_thread(|| {
        let (ui, log) = question_unit("Clear", true);
        assert_eq!(question_stop(&ui), "question");
        keys(&ui, "Escape");
        pump(100);
        pump(100);
        assert_eq!(question_stop(&ui), "dialog");
        assert_eq!(log.take(), ["cancelled"]);
        keys(&ui, "Escape");
        assert_eq!(log.take(), ["dismissed"]);

        for (label, expected) in [("Clear", &["answered"][..]), ("", &[][..])] {
            let (ui, log) = question_unit(label, true);
            keys(&ui, "Return");
            assert_eq!(log.take(), expected);
        }

        let (ui, log) = question_unit("Clear", false);
        keys(&ui, "Escape");
        click_at(&ui, 20.0, 380.0);
        assert_eq!(question_stop(&ui), "question");
        assert_eq!(log.take(), [] as [&str; 0]);
        assert!(!exists(&ui, "Cancel"));

        let (ui, log) = question_unit("Clear", true);
        click(&find(&ui, AccessibleRole::Button, "Keep"));
        pump(100);
        pump(100);
        assert_eq!(question_stop(&ui), "dialog");
        assert_eq!(log.take(), [] as [&str; 0]);

        let (ui, _) = question_unit("Clear", true);
        ui.set_dialog_open(false);
        ui.set_question_open(false);
        ui.set_window_question_open(true);
        pump(0);
        ui.set_dialog_open(true);
        pump(0);
        assert_eq!(question_stop(&ui), "window-question");
    });
}
