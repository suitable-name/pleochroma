//! The Android Back commit (API 33+, from `BackNavigationController` through JNI).
//!
//! It calls `Navigation.commit` directly. It does not dispatch an Escape key for
//! `AppWindow`'s root `FocusScope` to commit: a key only reaches the item that has keyboard
//! focus: once a text field, choice field or stepper has taken focus and its page is hidden,
//! Slint drops the focus altogether (`WindowInner::process_key_input`), every later Escape
//! goes nowhere, and Back does nothing. The app has no `PopupWindow` that Escape
//! would have to close first. `commit` checks the target and the version and advances the
//! version itself, so a duplicate queued callback for the same gesture is still rejected.
use crate::{AppWindow, Navigation};
use slint::ComponentHandle;

pub fn back(window: &AppWindow, target: i32, version: i32) {
    let navigation = window.global::<Navigation>();
    if target == 0 || navigation.get_target() != target || navigation.get_version() != version {
        tracing::debug!(
            target,
            version,
            current_target = navigation.get_target(),
            current_version = navigation.get_version(),
            "stale Back commit ignored"
        );
        return;
    }
    if !navigation.invoke_commit(target, version) {
        tracing::warn!(target, version, "Back commit refused");
    }
}
