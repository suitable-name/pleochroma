//! The width of the stone on the picture: the one reader of it, and the sentences of the SIZE
//! section.

use crate::{MainWindow, SettingsModel, bridge::render_thread::RenderContext};
use pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM;
use slint::ComponentHandle;
use std::sync::{Mutex, PoisonError};

/// The width in millimeters the stone on the picture is drawn at; 0.0 is "not set".
///
/// The plain lock on purpose: `RenderContext::lock` may cancel work when its guard ends, which a
/// reader does not want.
pub(in crate::gui) fn shown_width(render_ctx: &Mutex<RenderContext>) -> f32 {
    render_ctx
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .stone_width_mm
}

/// Tells the panels about the width in millimeters the stone on the picture is drawn at; 0.0 is
/// "not set".
pub(in crate::gui) fn push_shown_width(ui: &MainWindow, stone_width_mm: f32) {
    let settings = ui.global::<SettingsModel>();
    settings.set_library_width_note(library_width_note(stone_width_mm).into());
    settings.set_job_width_note(job_width_note(stone_width_mm).into());
}

/// What the SIZE section says about a library design.
fn library_width_note(stone_width_mm: f32) -> String {
    width_text(stone_width_mm).map_or_else(
        || {
            format!(
                "{PHYSICS_DEFAULT_STONE_WIDTH_MM} mm, the default for a library design. Open the design for editing to set its width."
            )
        },
        |text| {
            format!("{text} mm, from the design file. Open the design for editing to change it.")
        },
    )
}

/// What it says about the stone of a render job.
fn job_width_note(stone_width_mm: f32) -> String {
    width_text(stone_width_mm).map_or_else(
        || "The job does not say how wide the stone is.".to_owned(),
        |text| format!("{text} mm, from the job."),
    )
}

/// The width with at most two decimals and no trailing zeros; `None` for a width that is not set:
/// not finite, not positive, or "0" after rounding.
fn width_text(stone_width_mm: f32) -> Option<String> {
    if !stone_width_mm.is_finite() {
        return None;
    }
    let rounded = (f64::from(stone_width_mm) * 100.0).round() / 100.0;
    (rounded > 0.0).then(|| format!("{rounded}"))
}

#[cfg(test)]
mod tests;
