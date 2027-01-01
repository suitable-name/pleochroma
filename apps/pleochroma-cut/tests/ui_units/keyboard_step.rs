//! Answers the arrow keys of a menu in a unit as the app does.

use pleochroma_cut_ui_units::{KeyboardModel, step_focus};
use slint::ComponentHandle;

/// Answers `KeyboardModel.step`: the keyboard goes to the next focus stop, or the previous one.
pub fn answer_steps<C>(ui: &C)
where
    C: ComponentHandle + 'static,
    for<'a> KeyboardModel<'a>: slint::Global<'a, C>,
{
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_step(move |forward| {
        if let Some(ui) = weak.upgrade() {
            step_focus(&ui, forward);
        }
    });
}
