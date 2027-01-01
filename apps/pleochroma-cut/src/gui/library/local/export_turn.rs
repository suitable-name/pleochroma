//! The one library export a window runs at a time, from the click to its last message.

use crate::{
    MainWindow,
    gui::{messages::MessageKind, show_toast, window_local::window_local},
};
use std::{cell::Cell, rc::Rc};

/// What a second export is told while one is open.
const STILL_OPEN: &str = "A library export is still open. Finish or cancel it first.";

#[derive(Default)]
struct Running(Rc<Cell<bool>>);

window_local! {
    /// Whether an export of a library design runs in the window.
    static RUNNING: Running, holds: |_| false;
}

/// The one export of the window. Dropping it lets the next one start.
///
/// It holds an `Rc`, so it stays on the window thread.
pub(in crate::gui::library) struct ExportTurn(Rc<Cell<bool>>);

impl Drop for ExportTurn {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Starts an export, or says that one is open and gives `None`.
pub(in crate::gui::library) fn begin(ui: &MainWindow) -> Option<ExportTurn> {
    let running = RUNNING.with(|running| Rc::clone(&running.0));
    if running.replace(true) {
        show_toast(ui, STILL_OPEN, MessageKind::Info);
        return None;
    }
    Some(ExportTurn(running))
}

#[cfg(test)]
mod tests {
    use super::{STILL_OPEN, begin};
    use crate::{MainWindow, MessageModel};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn one_export_per_window_and_the_turn_comes_back() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let turn = begin(&ui);
            assert!(turn.is_some());

            assert!(begin(&ui).is_none());
            assert_eq!(ui.get_toast_message(), STILL_OPEN);
            assert_eq!(ui.global::<MessageModel>().get_kind(), "info");

            // A continuation that is never run drops what it holds.
            let never_run: Box<dyn FnOnce()> = Box::new(move || drop(turn));
            drop(never_run);
            let turn = begin(&ui);
            assert!(turn.is_some());

            let panicked = catch_unwind(AssertUnwindSafe(move || {
                let _held = turn;
                panic!("the chain ends by a panic");
            }));
            assert!(panicked.is_err());
            assert!(begin(&ui).is_some());
        });
    }
}
