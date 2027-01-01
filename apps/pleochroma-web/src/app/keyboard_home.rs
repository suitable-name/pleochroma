//! Tells the kit's keyboard watcher what holds the keyboard in the page, and moves it through the
//! entries of a menu.

use crate::{AppWindow, KeyboardHolder, KeyboardModel};
use pleochroma_ui_kit::keyboard::Holder;
use slint::{ComponentHandle, private_unstable_api::re_exports::WindowInner};

/// Answers `KeyboardModel.holder`, `context_menu` and `step` for the page's window. Called once.
pub fn watch(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_context_menu(move || {
        weak.upgrade()
            .is_some_and(|ui| pleochroma_ui_kit::keyboard::context_menu(ui.window()))
    });
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_step(move |forward| {
        if let Some(ui) = weak.upgrade() {
            let window = WindowInner::from_pub(ui.window());
            if forward {
                window.focus_next_item();
            } else {
                window.focus_previous_item();
            }
        }
    });
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        weak.upgrade().map_or(KeyboardHolder::Control, |ui| {
            match pleochroma_ui_kit::keyboard::holder(ui.window()) {
                Holder::Control => KeyboardHolder::Control,
                Holder::Line => KeyboardHolder::Line,
                Holder::Text => KeyboardHolder::Text,
                Holder::Popup => KeyboardHolder::Popup,
                Holder::Nothing => KeyboardHolder::Nothing,
            }
        })
    });
}
