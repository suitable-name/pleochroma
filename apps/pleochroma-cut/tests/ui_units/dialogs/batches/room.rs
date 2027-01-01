//! The room the preview question leaves for its scroll bar.

use crate::scrolling::{clear_of_the_bar, scroll_to, turn_down};
use pleochroma_cut_ui_units::{
    AccessibleRole, BatchModel, ElementHandle, PreviewBatchDialogUnit, find, find_id, on_ui_thread,
    pump,
};
use slint::ComponentHandle as _;

/// The scrolled area of the question.
const LIST: &str = "PreviewBatchDialog::offer-scroll";

/// The question for three designs in a window of this size.
fn question(width: f32, height: f32, from_import: bool) -> PreviewBatchDialogUnit {
    let ui = PreviewBatchDialogUnit::new().expect("the unit is built");
    pleochroma_cut_ui_units::resize!(ui, width, height);
    let model = ui.global::<BatchModel>();
    model.set_preview_offer_from_import(from_import);
    model.set_preview_offer_count(3);
    model.set_preview_confirming(true);
    model.set_preview_visible(true);
    pump(0);
    ui
}

/// Scrolls until the control called `label` is in view and returns it.
fn reveal(ui: &PreviewBatchDialogUnit, role: AccessibleRole, label: &str) -> ElementHandle {
    scroll_to(ui, LIST, label);
    // The caption of a slider comes into view before the slider under it.
    turn_down(ui, LIST);
    find(ui, role, label)
}

#[test]
fn no_control_lies_under_the_scroll_bar() {
    on_ui_thread(|| {
        let ui = question(640.0, 480.0, false);
        for (role, label) in [
            (AccessibleRole::RadioButton, "Black"),
            (AccessibleRole::Slider, "Preview Image Size"),
            (AccessibleRole::Slider, "Preview Samples"),
        ] {
            let control = reveal(&ui, role, label);
            assert!(clear_of_the_bar(&control, &find_id(&ui, LIST)), "{label}");
        }
    });
}

#[test]
fn the_room_for_the_bar_does_not_depend_on_the_window() {
    on_ui_thread(|| {
        for (height, from_import) in [(1100.0, false), (480.0, false), (1100.0, true)] {
            let ui = question(900.0, height, from_import);
            let slider = reveal(&ui, AccessibleRole::Slider, "Preview Image Size");
            let list = find_id(&ui, LIST);
            let end =
                |element: &ElementHandle| element.absolute_position().x + element.size().width;
            let room = end(&list) - end(&slider);
            assert!(
                (room - 14.0).abs() <= 0.5,
                "{height} {from_import}: {room}"
            );
        }
    });
}
