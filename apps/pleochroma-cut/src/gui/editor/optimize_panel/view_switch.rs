//! The segments "Search", "Tune" and "Paths" of the Optimize tab, which only say which of them
//! was picked.

use crate::{MainWindow, OptimizeModel};
use pleochroma_editor::guide::OptimizeView;
use slint::ComponentHandle as _;

/// The view that number `index` of `OptimizeModel.show_view` names.
pub(super) const fn optimize_view_at(index: i32) -> Option<OptimizeView> {
    match index {
        0 => Some(OptimizeView::Search),
        1 => Some(OptimizeView::Tune),
        2 => Some(OptimizeView::Paths),
        _ => None,
    }
}

/// Answers `OptimizeModel.show_view`.
pub(super) fn register_show_view(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<OptimizeModel>().on_show_view(move |index| {
        if let Some(view) = optimize_view_at(index)
            && let Some(ui) = ui_weak.upgrade()
        {
            crate::gui::commands::show_optimize_view(&ui, view);
        }
    });
}
