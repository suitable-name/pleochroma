//! Which view of the Optimize tab shows: Search, Tune or Paths.

use crate::{MainWindow, TuneModel};
use pleochroma_editor::guide::OptimizeView;
use slint::ComponentHandle as _;

/// Puts the Optimize tab on `view`. The one place that writes which view shows.
pub fn show_optimize_view(ui: &MainWindow, view: OptimizeView) {
    if view == OptimizeView::Paths {
        crate::gui::editor::show_paths_view(ui);
        return;
    }
    crate::gui::editor::leave_paths_view(ui);
    let tune = ui.global::<TuneModel>();
    tune.set_active(view == OptimizeView::Tune);
    tune.invoke_mode_changed();
}

/// Ends the Tune view because Paths takes its place.
pub fn leave_tune_view(ui: &MainWindow) {
    let tune = ui.global::<TuneModel>();
    if tune.get_active() {
        tune.set_active(false);
        tune.invoke_mode_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::{leave_tune_view, show_optimize_view};
    use crate::{MainWindow, PathsModel, TuneModel};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_editor::guide::OptimizeView;
    use slint::ComponentHandle as _;

    /// The window, and the log of what the Tune view is told.
    fn window() -> (MainWindow, Calls<()>) {
        let ui = MainWindow::new().expect("the window is built");
        let told = Calls::<()>::default();
        let sink = told.sink();
        ui.global::<TuneModel>().on_mode_changed(move || sink(()));
        (ui, told)
    }

    #[test]
    fn each_view_of_the_optimize_tab_is_reached_from_each_other() {
        on_ui_thread(|| {
            let (ui, told) = window();
            let tune = ui.global::<TuneModel>();
            let paths = ui.global::<PathsModel>();
            let views = [OptimizeView::Search, OptimizeView::Tune, OptimizeView::Paths];
            for from in views {
                for to in views {
                    show_optimize_view(&ui, from);
                    drop(told.take());
                    show_optimize_view(&ui, to);
                    let flags = (tune.get_active(), paths.get_active());
                    let expected = match to {
                        OptimizeView::Search => (false, false),
                        OptimizeView::Tune => (true, false),
                        OptimizeView::Paths => (false, true),
                    };
                    assert_eq!(flags, expected, "{from:?} to {to:?}");
                    let calls = usize::from(to != OptimizeView::Paths || from == OptimizeView::Tune);
                    assert_eq!(told.take().len(), calls, "{from:?} to {to:?}");
                }
            }
        });
    }

    #[test]
    fn leaving_tune_for_paths_ends_only_tune() {
        on_ui_thread(|| {
            let (ui, told) = window();
            let tune = ui.global::<TuneModel>();
            tune.set_active(true);
            leave_tune_view(&ui);
            assert!(!tune.get_active());
            assert_eq!(told.take().len(), 1);
            leave_tune_view(&ui);
            assert!(!tune.get_active());
            assert_eq!(told.take().len(), 0);
        });
    }
}
