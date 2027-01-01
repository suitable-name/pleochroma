//! The rows the shortcut overlay is given.

use super::*;
use slint::{ComponentHandle as _, Model as _};

/// One block of rows for each heading, in the order of [`Context::ALL`].
#[test]
fn the_rows_of_a_shortcut_group_are_adjacent() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        setup_shortcuts_overlay(&ui);
        let mut headings: Vec<String> = ui
            .global::<crate::ShortcutsModel>()
            .get_shortcuts()
            .iter()
            .map(|row| row.context.to_string())
            .collect();
        headings.dedup();
        assert_eq!(headings, Context::ALL.map(Context::heading));
    });
}
