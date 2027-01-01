//! The Rust side of `MenuText` (`ui/models/menu_text.slint`): the titles of the menu bar as the
//! system has to be given them, so that a name is shown as it is written.

use crate::{MainWindow, MenuText};
use slint::ComponentHandle;

/// Whether the system draws the menu bar. Its titles use `&` to mark a letter and `&&` for the
/// character.
const NATIVE_MENU_BAR: bool =
    cfg!(any(target_os = "windows", target_os = "macos")) && !cfg!(feature = "ui-harness");

/// `text` as a menu title: with each `&` doubled for a native menu bar, else as it is.
fn title(text: &str, native: bool) -> String {
    if native {
        text.replace('&', "&&")
    } else {
        text.to_owned()
    }
}

/// Answers `MenuText`. Called once, right after the main window is built.
pub(in crate::gui) fn install(ui: &MainWindow) {
    let model = ui.global::<MenuText>();
    model.on_escaped(|text| title(&text, NATIVE_MENU_BAR).into());
    model.set_ready(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_native_menu_title_keeps_its_ampersand() {
        for (text, native, expected) in [
            ("Lighting & Environment...", true, "Lighting && Environment..."),
            ("Lighting & Environment...", false, "Lighting & Environment..."),
            (
                "D:\\Smith & Co\\a&b.psdd",
                true,
                "D:\\Smith && Co\\a&&b.psdd",
            ),
            ("a&&b", true, "a&&&&b"),
            ("Save (Ctrl+S)", true, "Save (Ctrl+S)"),
            ("", true, ""),
        ] {
            assert_eq!(title(text, native), expected, "{text} {native}");
        }
    }

    #[test]
    fn the_menu_asks_rust_only_after_the_handler_is_there() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let menu = ui.global::<MenuText>();
            assert!(!menu.get_ready());
            assert_eq!(menu.invoke_title("A & B".into()), "A & B");

            install(&ui);
            assert!(menu.get_ready());
            assert_eq!(
                menu.invoke_title("A & B".into()),
                title("A & B", NATIVE_MENU_BAR).as_str()
            );
        });
    }
}
