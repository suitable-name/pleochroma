//! Answers `KeyboardModel.holder` of a unit as the app does, for the dialogs that ask.

/// Answers `KeyboardModel.holder` of a unit as the app does.
///
/// The caller imports the names the body uses: `KeyboardModel`, `KeyboardHolder`,
/// `keyboard_is_held`, `focus_path` and `slint::ComponentHandle`.
macro_rules! answer_holder {
    ($ui:expr) => {{
        let weak = $ui.as_weak();
        $ui.global::<KeyboardModel>()
            .on_holder(move || match weak.upgrade() {
                Some(ui) if keyboard_is_held(&ui) => {
                    if focus_path(&ui)
                        .iter()
                        .any(|name| name.ends_with("::text-input"))
                    {
                        KeyboardHolder::Line
                    } else {
                        KeyboardHolder::Control
                    }
                }
                _ => KeyboardHolder::Nothing,
            });
    }};
}
pub(crate) use answer_holder;
