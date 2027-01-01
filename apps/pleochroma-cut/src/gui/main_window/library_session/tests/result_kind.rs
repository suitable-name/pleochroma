//! The result line of the banner is written together with its kind.

use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;

use crate::{LibrarySessionModel, MainWindow, gui::main_window::library_session::report};

#[test]
fn a_result_carries_its_kind() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibrarySessionModel>();
        for (ok, text) in [
            (false, "Could not export the temporary library. disk full"),
            (true, "Exported a library copy to C:/copy.db."),
            (true, ""),
        ] {
            report(&model, ok, text);
            assert_eq!(model.get_result_ok(), ok, "{text}");
            assert_eq!(model.get_result(), text);
        }
    });
}
