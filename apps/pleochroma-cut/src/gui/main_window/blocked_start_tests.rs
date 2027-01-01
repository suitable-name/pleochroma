//! What a start whose library is blocked offers: the shortcut list, the palette and their keys.

use crate::{
    CommandModel, CommandPaletteModel, LibraryModel, LibrarySessionModel, MainWindow, PaletteRow,
    ShortcutsModel,
    gui::{
        commands::{install_command_model, setup_command_palette},
        editor::shortcuts::{SHORTCUTS, setup_shortcuts_overlay},
        keyboard_home, window_local,
    },
};
use pleochroma_cut_ui_units::{keys, on_ui_thread, pump};
use slint::{ComponentHandle as _, Model as _};

/// A window wired as far as the shortcut list and the palette need it, its library blocked.
fn blocked_window() -> MainWindow {
    let ui = MainWindow::new().expect("the window is built");
    keyboard_home::watch(&ui);
    install_command_model(&ui);
    setup_shortcuts_overlay(&ui);
    setup_command_palette(&ui);
    ui.global::<LibrarySessionModel>().set_blocked(true);
    ui.global::<LibraryModel>().set_panel_collapsed(true);
    ui
}

/// Lets a closed surface go and the watcher call the keyboard home: the watcher's repeating
/// timer fires at most once per `pump`, and the surface goes at the end of one.
fn settle() {
    pump(0);
    pump(100);
    pump(100);
}

#[test]
fn the_shortcut_list_the_palette_and_their_keys_work_without_a_library() {
    on_ui_thread(|| {
        let ui = blocked_window();
        let shortcuts = ui.global::<ShortcutsModel>();
        assert_eq!(shortcuts.get_shortcuts().row_count(), SHORTCUTS.len());

        let palette = ui.global::<CommandPaletteModel>();
        for chord in ["Ctrl+K", "Ctrl+Shift+P"] {
            keys(&ui, chord);
            assert!(palette.get_open(), "{chord}");
            assert!(palette.get_rows().row_count() > 0, "{chord}");
            palette.invoke_close_palette();
            settle();
        }

        keys(&ui, "?");
        assert!(shortcuts.get_open());
        shortcuts.set_open(false);
        settle();

        let library = ui.global::<LibraryModel>();
        keys(&ui, "Ctrl+F");
        assert!(library.get_panel_collapsed(), "the search box is hidden");
        ui.global::<LibrarySessionModel>().set_blocked(false);
        keys(&ui, "Ctrl+F");
        assert!(!library.get_panel_collapsed());
        window_local::release_all();
    });
}

#[test]
fn f1_opens_context_help_before_the_library_and_reports_a_refused_window() {
    on_ui_thread(|| {
        let ui = blocked_window();
        crate::gui::help::setup_help_callbacks(&ui);
        crate::gui::messages::work_in_main();
        let refused = crate::harness_support::refuse_next_window("HelpWindow");

        keys(&ui, "F1");

        assert!(refused.reached());
        let message = ui.global::<crate::MessageModel>();
        assert!(message.get_text().starts_with("Could not show the help window:"));
        assert_eq!(message.get_kind(), "error");
        crate::gui::help::close_help_window();
        window_local::release_all();
    });
}

#[test]
fn the_palette_says_why_a_library_command_waits() {
    on_ui_thread(|| {
        let ui = blocked_window();
        let commands = ui.global::<CommandModel>();
        for (id, reason) in [
            ("edit.preferences", ""),
            ("help.manual", ""),
            ("help.context", ""),
            ("help.glossary", ""),
            ("help.shortcuts", ""),
            ("help.material_reference", "The library is not open yet."),
            ("tools.plan_rough", "The library is not open yet."),
            ("file.save", "The library is not open yet."),
        ] {
            assert_eq!(commands.invoke_why_not(id.into()), reason, "{id}");
        }

        keys(&ui, "Ctrl+K");
        let rows: Vec<PaletteRow> = ui
            .global::<CommandPaletteModel>()
            .get_rows()
            .iter()
            .collect();
        let glossary = rows
            .iter()
            .find(|row| row.title == "Glossary")
            .expect("the glossary is listed");
        assert_eq!(glossary.reason, "");
        let waiting = rows
            .iter()
            .find(|row| !row.reason.is_empty())
            .expect("a command that waits");
        assert_eq!(waiting.reason, "The library is not open yet");
        window_local::release_all();
    });
}
