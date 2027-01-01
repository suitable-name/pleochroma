//! Answers each window's keyboard model from Slint's current focus.

use crate::{KeyboardHolder, KeyboardModel};
use pleochroma_ui_kit::keyboard::Holder;
use slint::{
    ComponentHandle, Window,
    private_unstable_api::re_exports::WindowInner,
};

/// What holds the keyboard in this window.
pub fn holder(window: &Window) -> KeyboardHolder {
    match pleochroma_ui_kit::keyboard::holder(window) {
        Holder::Control => KeyboardHolder::Control,
        Holder::Line => KeyboardHolder::Line,
        Holder::Text => KeyboardHolder::Text,
        Holder::Popup => KeyboardHolder::Popup,
        Holder::Nothing => KeyboardHolder::Nothing,
    }
}

/// Whether a text field has the keyboard.
#[must_use]
pub const fn typing(held: KeyboardHolder) -> bool {
    matches!(held, KeyboardHolder::Line | KeyboardHolder::Text)
}

/// A window that has been dropped answers as though it still held the keyboard.
fn held_by(window: Option<&Window>) -> KeyboardHolder {
    window.map_or(KeyboardHolder::Control, holder)
}

/// Moves the keyboard to the next focus stop, or the previous one, as Tab and Shift+Tab do.
fn step(window: &Window, forward: bool) {
    let runtime = WindowInner::from_pub(window);
    if forward {
        runtime.focus_next_item();
    } else {
        runtime.focus_previous_item();
    }
}

/// Answers the keyboard model. Called once, right after a window is built.
pub fn watch<W>(ui: &W)
where
    W: ComponentHandle + 'static,
    for<'a> KeyboardModel<'a>: slint::Global<'a, W>,
{
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::note_holder_question();
        held_by(weak.upgrade().as_ref().map(ComponentHandle::window))
    });
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_step(move |forward| {
        if let Some(ui) = weak.upgrade() {
            step(ui.window(), forward);
        }
    });
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>()
        .on_context_menu(move || {
            weak.upgrade()
                .is_some_and(|ui| pleochroma_ui_kit::keyboard::context_menu(ui.window()))
        });
}

/// Stops polling a window kept for reopening and closes its popup menus.
pub fn hidden<W>(ui: &W)
where
    W: ComponentHandle + 'static,
    for<'a> KeyboardModel<'a>: slint::Global<'a, W>,
{
    ui.global::<KeyboardModel>().set_shown(false);
    WindowInner::from_pub(ui.window()).close_all_popups();
}

/// Starts polling again and returns the keyboard to the topmost surface.
pub fn shown<W>(ui: &W)
where
    W: ComponentHandle + 'static,
    for<'a> KeyboardModel<'a>: slint::Global<'a, W>,
{
    let model = ui.global::<KeyboardModel>();
    model.set_shown(true);
    model.invoke_call_home();
}

#[cfg(test)]
mod tests {
    use super::{held_by, hidden, holder, shown, typing, watch};
    use crate::{
        BatchModel, CommandModel, CommandPaletteModel, CompareWindow, EditorModel, JobEditModel,
        KeyboardHolder, KeyboardModel, LibraryModel, MainWindow, PathsWindow, PreferencesModel,
        ShortcutsModel, UpdateModel,
    };
    use pleochroma_cut_ui_units::{
        Calls, TypingUnit, keyboard_is_held, keys, on_ui_thread, pump,
    };
    use slint::{
        ComponentHandle, SharedString,
        platform::{Key, WindowEvent},
        private_unstable_api::re_exports::{FocusReason, WindowInner},
    };

    /// The main window with its shortcuts live, and the ids of the commands the keys run.
    fn shortcut_window() -> (MainWindow, Calls<SharedString>) {
        let ui = MainWindow::new().expect("the window is built");
        watch(&ui);
        ui.global::<EditorModel>().set_enabled(true);
        let ran = Calls::<SharedString>::default();
        ui.global::<CommandModel>().on_run(ran.sink());
        ui.global::<KeyboardModel>().invoke_call_home();
        pump(150);
        (ui, ran)
    }

    /// Presses `text` with Ctrl, and with Shift when `shift` is set, in the case it is given.
    fn press(ui: &MainWindow, text: &str, shift: bool) {
        let window = ui.window();
        let mut held = vec![SharedString::from(Key::Control)];
        if shift {
            held.push(Key::Shift.into());
        }
        for key in &held {
            window.dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
        }
        window.dispatch_event(WindowEvent::KeyPressed { text: text.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: text.into() });
        for key in held.iter().rev() {
            window.dispatch_event(WindowEvent::KeyReleased { text: key.clone() });
        }
        pump(0);
    }

    #[test]
    fn caps_lock_does_not_change_which_command_a_shortcut_runs() {
        on_ui_thread(|| {
            let (ui, ran) = shortcut_window();
            for (letter, shift, command) in [
                ("s", false, "file.save"),
                ("s", true, "file.save_as"),
                ("z", false, "edit.undo"),
                ("z", true, "edit.redo"),
                ("y", false, "edit.redo"),
                ("n", false, "file.new"),
                ("o", false, "file.open"),
                ("e", false, "view.fold_panel"),
                ("k", true, "history.keep_trial"),
                ("f", true, "tiers.filter"),
            ] {
                for text in [letter.to_owned(), letter.to_uppercase()] {
                    press(&ui, &text, shift);
                    let calls: Vec<String> = ran.take().iter().map(ToString::to_string).collect();
                    assert_eq!(calls, [command], "{text} with Shift {shift}");
                }
            }
        });
    }

    #[test]
    fn the_two_keys_that_are_no_commands_ignore_caps_lock_too() {
        on_ui_thread(|| {
            let (ui, ran) = shortcut_window();
            let library = ui.global::<LibraryModel>();
            let palette = ui.global::<CommandPaletteModel>();
            for text in ["f", "F"] {
                library.set_panel_collapsed(true);
                press(&ui, text, false);
                assert!(!library.get_panel_collapsed(), "{text} unfolds the list");
            }
            for (text, shift) in [("k", false), ("K", false), ("p", true), ("P", true)] {
                press(&ui, text, shift);
                assert!(palette.get_open(), "{text} opens the palette");
                palette.invoke_close_palette();
                settle();
            }
            library.set_panel_collapsed(true);
            press(&ui, "f", true);
            assert!(library.get_panel_collapsed(), "Ctrl+Shift+F is the tier filter");
            let calls: Vec<String> = ran.take().iter().map(ToString::to_string).collect();
            assert_eq!(calls, ["tiers.filter"]);
        });
    }

    #[test]
    fn enter_for_the_visible_question_never_starts_a_hidden_batch() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            watch(&ui);
            ui.global::<EditorModel>().set_enabled(true);
            let update = ui.global::<UpdateModel>();
            let answered = Calls::<bool>::default();
            update.on_consent_answered(answered.sink());
            let batch = ui.global::<BatchModel>();
            let started = Calls::<()>::default();
            let sink = started.sink();
            batch.on_preview_generate_confirmed(move || sink(()));
            let sink = started.sink();
            batch.on_preview_generate_solid_confirmed(move || sink(()));
            let sink = started.sink();
            batch.on_preview_generate_ray_confirmed(move || sink(()));

            update.set_consent_pending(true);
            pump(150);
            batch.set_preview_offer_count(2);
            batch.set_preview_confirming(true);
            batch.set_preview_visible(true);
            pump(150);
            keys(&ui, "Return");
            pump(0);
            assert_eq!(answered.take(), [] as [bool; 0]);
            assert_eq!(started.take().len(), 1, "the key belongs to the offer");

            batch.set_preview_confirming(false);
            batch.set_preview_visible(false);
            pump(150);
            keys(&ui, "Return");
            pump(0);
            assert_eq!(answered.take(), [true]);
            assert_eq!(started.take().len(), 0);
        });
    }

    /// Lets a removed surface go and the watcher call the keyboard home: the watcher's repeating
    /// timer fires at most once per `pump`.
    fn settle() {
        pump(0);
        pump(100);
        pump(100);
    }

    /// The commands that ran since the last call.
    fn names(ran: &Calls<SharedString>) -> Vec<String> {
        ran.take().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_keyboard_works_after_the_write_question_is_gone() {
        on_ui_thread(|| {
            let (ui, ran) = shortcut_window();
            let editor = ui.global::<EditorModel>();
            let questions: [(&str, &dyn Fn(bool)); 2] = [
                ("write", &|open| editor.set_write_confirm_open(open)),
                ("start-up", &|open| {
                    let path = if open { "C:/work/round.psdd" } else { "" };
                    editor.set_startup_restore_path(path.into());
                }),
            ];
            for (question, set_open) in questions {
                set_open(true);
                settle();
                keys(&ui, "Ctrl+S");
                assert_eq!(names(&ran), [] as [&str; 0], "under the {question} question");
                set_open(false);
                settle();
                keys(&ui, "Ctrl+S");
                assert_eq!(names(&ran), ["file.save"], "after the {question} question");
                assert!(keyboard_is_held(&ui), "after the {question} question");
            }
        });
    }

    #[test]
    fn the_palette_over_a_dialog_gives_the_keyboard_to_the_dialog() {
        on_ui_thread(|| {
            let (ui, ran) = shortcut_window();
            let preferences = ui.global::<PreferencesModel>();
            let palette = ui.global::<CommandPaletteModel>();
            preferences.set_dialog_open(true);
            settle();
            palette.invoke_open_palette();
            settle();

            keys(&ui, "Escape");
            settle();
            assert!(!palette.get_open(), "Escape closes the palette");
            assert!(preferences.get_dialog_open(), "and nothing else");

            keys(&ui, "Ctrl+Z");
            keys(&ui, "Ctrl+S");
            assert_eq!(names(&ran), [] as [&str; 0], "no shortcut reaches the design");

            keys(&ui, "Escape");
            settle();
            assert!(!preferences.get_dialog_open(), "Escape reaches the dialog");

            keys(&ui, "Ctrl+S");
            assert_eq!(names(&ran), ["file.save"], "the main window has the keyboard");
        });
    }

    #[test]
    fn the_keyboard_is_home_as_soon_as_the_palette_or_the_shortcut_list_closes() {
        on_ui_thread(|| {
            let (ui, ran) = shortcut_window();
            let palette = ui.global::<CommandPaletteModel>();
            let shortcuts = ui.global::<ShortcutsModel>();
            let surfaces: [(&str, &dyn Fn()); 2] = [
                ("palette", &|| palette.invoke_open_palette()),
                ("shortcut list", &|| shortcuts.set_open(true)),
            ];
            for (surface, open) in surfaces {
                open();
                settle();
                keys(&ui, "Escape");
                // No time passes, so the watcher's tick cannot be what helps.
                pump(0);
                keys(&ui, "Ctrl+S");
                assert_eq!(names(&ran), ["file.save"], "after the {surface}");
                settle();
            }
        });
    }

    #[test]
    fn a_question_over_a_dialog_gives_the_keyboard_back_to_it() {
        on_ui_thread(|| {
            let (ui, ran) = shortcut_window();
            let job = ui.global::<JobEditModel>();
            let cancelled = Calls::<()>::default();
            let sink = cancelled.sink();
            job.on_cancel(move || sink(()));
            job.set_open(true);
            settle();
            job.set_requeue_question_open(true);
            settle();
            job.set_requeue_question_open(false);
            settle();

            keys(&ui, "Escape");
            assert_eq!(cancelled.take().len(), 1, "Escape reaches the dialog");
            assert_eq!(names(&ran), [] as [&str; 0]);
        });
    }

    #[test]
    fn a_window_that_is_gone_holds_a_control() {
        assert_eq!(held_by(None), KeyboardHolder::Control);
    }

    #[test]
    fn a_text_field_a_spin_box_and_a_name_prompt_count_as_typing() {
        on_ui_thread(|| {
            let ui = TypingUnit::new().expect("the unit is built");
            let held = |ui: &TypingUnit| holder(ui.window());
            let mut seen = Vec::new();
            for _ in 0..3 {
                keys(&ui, "Tab");
                seen.push(held(&ui));
            }
            ui.set_renaming(true);
            pump(0);
            seen.push(held(&ui));
            assert_eq!(
                seen,
                [
                    KeyboardHolder::Line,
                    KeyboardHolder::Line,
                    KeyboardHolder::Control,
                    KeyboardHolder::Line,
                ]
            );
            let typed: Vec<bool> = seen.into_iter().map(typing).collect();
            assert_eq!(typed, [true, true, false, true]);
        });
    }

    #[test]
    fn a_hidden_window_neither_polls_nor_keeps_a_menu() {
        on_ui_thread(|| {
            let ui = PathsWindow::new().expect("the window is built");
            let model = ui.global::<KeyboardModel>();
            watch(&ui);
            hidden(&ui);
            assert!(!model.get_shown());
            let home_call = model.get_home_call();
            shown(&ui);
            pump(0);
            assert!(model.get_shown());
            assert_eq!(model.get_home_call(), home_call + 1);
        });
    }

    /// Where in the window's item tree the keyboard is.
    fn place(ui: &CompareWindow) -> Option<u32> {
        WindowInner::from_pub(ui.window())
            .focus_item
            .borrow()
            .upgrade()
            .map(|item| item.index())
    }

    #[test]
    fn the_step_goes_where_tab_goes() {
        on_ui_thread(|| {
            let stepped = CompareWindow::new().expect("the window is built");
            let tabbed = CompareWindow::new().expect("the window is built");
            watch(&stepped);
            let model = stepped.global::<KeyboardModel>();
            for press in 0..2 {
                model.invoke_step(true);
                keys(&tabbed, "Tab");
                assert!(keyboard_is_held(&stepped), "step {press}");
                assert_eq!(place(&stepped), place(&tabbed), "step {press}");
            }
            keys(&stepped, "Tab");
            keys(&tabbed, "Tab");
            assert_eq!(place(&stepped), place(&tabbed));
            model.invoke_step(false);
            keys(&tabbed, "Shift+Tab");
            assert_eq!(place(&stepped), place(&tabbed));
        });
    }

    #[test]
    fn the_model_answers_what_the_runtime_holds() {
        on_ui_thread(|| {
            let ui = CompareWindow::new().expect("the window is built");
            let window = ui.window();
            let runtime = WindowInner::from_pub(window);
            let focused = runtime.focus_item.borrow().upgrade();
            if let Some(item) = focused {
                runtime.set_focus_item(&item, false, FocusReason::Programmatic);
            }
            assert!(!keyboard_is_held(&ui));

            let model = ui.global::<KeyboardModel>();
            assert_eq!(model.invoke_holder(), KeyboardHolder::Control);
            watch(&ui);
            assert_eq!(holder(window), KeyboardHolder::Nothing);
            assert_eq!(model.invoke_holder(), holder(window));
            assert_eq!(held_by(Some(window)), holder(window));

            keys(&ui, "Tab");
            assert!(keyboard_is_held(&ui));
            assert_ne!(holder(window), KeyboardHolder::Nothing);
            assert_eq!(model.invoke_holder(), holder(window));
            assert_eq!(held_by(Some(window)), holder(window));
        });
    }
}
