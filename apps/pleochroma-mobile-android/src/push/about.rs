//! The About page: app name, versions, the build id and the font license text.

use pleochroma_mobile_core::app_state::AppState;
use slint::ComponentHandle;

use crate::{About, AppWindow};

/// Pushes the version information from `state.about()`.
pub fn push(window: &AppWindow, state: &AppState) {
    let info = state.about();
    let about = window.global::<About>();
    about.set_app_name(info.app_name.into());
    about.set_app_version(info.app_version.into());
    about.set_pleochroma_version(info.pleochroma_version.into());
    about.set_build_id(info.build_id.into());
    // The font's license asks that its text travels with the app; the Licenses page shows it.
    about.set_font_license(pleochroma_text::LICENSE_TEXT.into());
}
