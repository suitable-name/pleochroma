//! The Angle Sweep dialog as a unit, shared by its tests.

use pleochroma_cut_ui_units::{
    KeyboardHolder, KeyboardModel, SweepDialogUnit, SweepModel, focus_path, holds_focus,
    keyboard_is_held, keys, pump,
};
use slint::ComponentHandle as _;

/// A length in pixels as Slint takes it.
fn length(pixels: u32) -> f32 {
    f32::from(u16::try_from(pixels).expect("a window size"))
}

/// The open dialog in `mode` in a window of `width` by `height`.
pub fn sweep_dialog(mode: i32, width: u32, height: u32) -> SweepDialogUnit {
    let ui = SweepDialogUnit::new().expect("the unit is built");
    pleochroma_cut_ui_units::resize!(ui, length(width), length(height));
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        if weak.upgrade().is_some_and(|ui| keyboard_is_held(&ui)) {
            KeyboardHolder::Control
        } else {
            KeyboardHolder::Nothing
        }
    });
    let model = ui.global::<SweepModel>();
    model.set_mode(mode);
    model.set_dialog_open(true);
    pump(100);
    ui
}

/// Presses Tab until the element `id` has the keyboard.
pub fn tab_to(ui: &SweepDialogUnit, id: &str) {
    for _ in 0..40 {
        if holds_focus(ui, id) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("{id} never had the keyboard: {:?}", focus_path(ui));
}
