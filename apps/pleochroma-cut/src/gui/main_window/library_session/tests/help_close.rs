//! The close of a blocked start takes the help window with it.

use super::*;
use crate::gui::help;

#[test]
fn closing_a_blocked_start_closes_the_help_window() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let waiting = Waiting::new("library.sqlite".into(), |_, _| ());
        assert!(matches!(
            close_blocked_start(&waiting),
            CloseRequestResponse::HideWindow
        ));

        help::open_topic(&ui, help::topics::CONTENTS).expect("the help window opens");
        assert!(help::harness_window().is_some());
        assert!(matches!(
            close_blocked_start(&waiting),
            CloseRequestResponse::HideWindow
        ));
        assert!(help::harness_window().is_none());
        crate::gui::window_local::release_all();
    });
}
