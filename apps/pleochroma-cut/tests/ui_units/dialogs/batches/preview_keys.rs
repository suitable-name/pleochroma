//! The preview question, its progress and its summary from the keyboard.

use crate::dialogs::tilt_dialog::tab_until;
use crate::holder::answer_holder;
use crate::scrolling::scroll_to;
use pleochroma_cut_ui_units::{
    AccessibleRole, BatchModel, Calls, KeyboardHolder, KeyboardModel, PreviewBatchDialogUnit,
    click_at, exists, find, focus_path, keyboard_is_held, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, SharedString};

/// What the dialog asked the program to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Generate,
    Dismiss,
    Close,
    Cancel,
}

/// The closed unit, answering the keyboard watcher, with every call recorded.
fn unit() -> (PreviewBatchDialogUnit, Calls<Asked>, Calls<SharedString>) {
    let ui = PreviewBatchDialogUnit::new().expect("the unit is built");
    answer_holder!(ui);
    let calls = Calls::<Asked>::default();
    let model = ui.global::<BatchModel>();
    let sink = calls.sink();
    model.on_preview_generate_confirmed(move || sink(Asked::Generate));
    let sink = calls.sink();
    model.on_preview_dismiss_offer(move || sink(Asked::Dismiss));
    let sink = calls.sink();
    model.on_preview_close(move || sink(Asked::Close));
    let sink = calls.sink();
    model.on_preview_cancel(move || sink(Asked::Cancel));
    let leaked = Calls::<SharedString>::default();
    ui.on_leaked(leaked.sink());
    (ui, calls, leaked)
}

/// Shows the question for three designs.
fn open_question(ui: &PreviewBatchDialogUnit) {
    let model = ui.global::<BatchModel>();
    model.set_preview_confirming(true);
    model.set_preview_offer_count(3);
    model.set_preview_visible(true);
    pump(0);
}

/// Whether some element on the focus path carries `name`.
fn focused_on(ui: &PreviewBatchDialogUnit, name: &str) -> bool {
    focus_path(ui).iter().any(|entry| entry.contains(name))
}

#[test]
fn the_preview_batch_keeps_the_keyboard_from_question_to_summary() {
    on_ui_thread(|| {
        let (ui, calls, leaked) = unit();
        open_question(&ui);
        let model = ui.global::<BatchModel>();

        tab_until(&ui, "Slider");
        model.set_preview_confirming(false);
        pump(0);
        pump(100);
        pump(100);
        assert!(focused_on(&ui, "PreviewBatchDialog"), "{:?}", focus_path(&ui));

        model.set_preview_done(true);
        pump(0);
        keys(&ui, "Return");
        assert_eq!(calls.take(), [Asked::Close]);
        assert_eq!(leaked.take(), [] as [slint::SharedString; 0]);
    });
}

/// Puts the dialog's state on the model of the open question.
type Setup = fn(&BatchModel<'_>);

fn regenerating(model: &BatchModel<'_>, missing_only: bool, missing: i32, count: i32) {
    model.set_preview_offer_regenerate(true);
    model.set_preview_offer_missing_only(missing_only);
    model.set_preview_offer_missing_count(missing);
    model.set_preview_offer_count(count);
}

fn running(model: &BatchModel<'_>) {
    model.set_preview_confirming(false);
    model.set_preview_batch_running(true);
}

fn summary(model: &BatchModel<'_>) {
    model.set_preview_confirming(false);
    model.set_preview_done(true);
}

/// The state, the key and what it asks.
const KEY_ROWS: [(&str, Setup, &str, Option<Asked>); 13] = [
    ("can start", |_| {}, "Return", Some(Asked::Generate)),
    (
        "counting",
        |model| model.set_preview_offer_counting(true),
        "Return",
        None,
    ),
    (
        "nothing missing",
        |model| regenerating(model, true, 0, 3),
        "Return",
        None,
    ),
    (
        "missing not counted",
        |model| regenerating(model, true, -1, 3),
        "Return",
        None,
    ),
    (
        "two missing",
        |model| regenerating(model, true, 2, 3),
        "Return",
        Some(Asked::Generate),
    ),
    (
        "all, not counted",
        |model| regenerating(model, false, -1, -1),
        "Return",
        None,
    ),
    (
        "all of three",
        |model| regenerating(model, false, -1, 3),
        "Return",
        Some(Asked::Generate),
    ),
    (
        "a batch already runs",
        |model| {
            regenerating(model, false, -1, 3);
            model.set_preview_batch_running(true);
        },
        "Return",
        None,
    ),
    ("question", |_| {}, "Escape", Some(Asked::Dismiss)),
    ("running", running, "Return", None),
    ("running", running, "Escape", None),
    ("summary", summary, "Return", Some(Asked::Close)),
    ("summary", summary, "Escape", Some(Asked::Close)),
];

#[test]
fn enter_and_escape_answer_each_state_of_the_preview_batch() {
    on_ui_thread(|| {
        for (name, setup, key, asked) in KEY_ROWS {
            let (ui, calls, leaked) = unit();
            open_question(&ui);
            setup(&ui.global::<BatchModel>());
            pump(0);
            keys(&ui, key);
            let expected: Vec<Asked> = asked.into_iter().collect();
            assert_eq!(calls.take(), expected, "{name}, {key}");
            assert!(leaked.take().is_empty(), "{name}, {key}");
            // Only Escape on a running batch puts the dialog aside.
            let hidden = name == "running" && key == "Escape";
            let visible = ui.global::<BatchModel>().get_preview_visible();
            assert_eq!(visible, !hidden, "{name}, {key}");
        }
        for (name, setup) in [("question", None), ("running", Some(running as Setup)), ("summary", Some(summary as Setup))] {
            let (ui, calls, _leaked) = unit();
            open_question(&ui);
            if let Some(setup) = setup {
                setup(&ui.global::<BatchModel>());
                pump(0);
            }
            click_at(&ui, 20.0, 20.0);
            assert!(calls.take().is_empty(), "{name}");
            assert!(ui.global::<BatchModel>().get_preview_visible(), "{name}");
        }
    });
}

#[test]
fn tab_and_shift_tab_stay_in_the_preview_batch() {
    on_ui_thread(|| {
        for setup in [None, Some(summary as Setup)] {
            let (ui, _calls, leaked) = unit();
            open_question(&ui);
            if let Some(setup) = setup {
                setup(&ui.global::<BatchModel>());
                pump(0);
            }
            for key in ["Tab", "Shift+Tab"] {
                for _ in 0..40 {
                    keys(&ui, key);
                    assert!(
                        focused_on(&ui, "PreviewBatchDialog"),
                        "{key}: {:?}",
                        focus_path(&ui)
                    );
                }
            }
            assert_eq!(leaked.take(), [] as [slint::SharedString; 0]);
        }

        let (ui, _calls, _leaked) = unit();
        open_question(&ui);
        keys(&ui, "Shift+Tab");
        assert!(
            focused_on(&ui, "PreviewBatchDialog::tip-button-from-import-2"),
            "{:?}",
            focus_path(&ui)
        );
    });
}

#[test]
fn the_heading_for_a_screen_reader_follows_the_state() {
    on_ui_thread(|| {
        let (ui, _calls, _leaked) = unit();
        open_question(&ui);
        let _ = find(&ui, AccessibleRole::Groupbox, "Generate Preview Images");
        running(&ui.global::<BatchModel>());
        pump(0);
        let _ = find(&ui, AccessibleRole::Groupbox, "Preview Images");
    });
}

#[test]
fn the_two_dialogs_show_the_one_name() {
    on_ui_thread(|| {
        let (ui, _calls, _leaked) = unit();
        open_question(&ui);
        for text in [
            "Preview Renderer",
            "Preview Backdrop",
            "You can change these later in the Advanced interface: Render tab, card Library Preview Images.",
        ] {
            scroll_to(&ui, "PreviewBatchDialog::offer_scroll", text);
            assert!(exists(&ui, text), "{text}");
        }
    });
}
