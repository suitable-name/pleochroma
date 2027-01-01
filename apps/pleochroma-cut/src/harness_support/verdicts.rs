//! The pure verdicts the tutorial video harness judges its waits by.
//!
//! They are the verdicts of the waits that end a tutorial video step: what a finished solve,
//! verdict, render, open, search, hover and variant choice must look like before a
//! lesson counts as having shown its outcome.
//!
//! No window and no app state, so they are unit-tested in `verdicts/tests.rs`; the video harness
//! (`tests/tutorial_videos`) calls them with what it read from the app.

mod history;
mod picture;
mod settlement;
#[cfg(test)]
mod tests;

pub use super::messages::toast_fails_step;
pub use crate::harness_effects::judges::tier_edits::{mirror_applied, rotation_applied};
pub use crate::bridge::render_thread::TraceFrame;
pub use crate::gui::rough_colour::wizard::fit_bound::fit_matches_input;
pub use history::{
    HistoryEditor, LIBRARY_STEPS, LibraryStep, TierFace, angles_read, check_library_steps,
    edit_after_undo, new_history_branch,
};
pub use picture::PictureWatch;
pub use settlement::{
    EditorPathLayout, GirdleSolveReadback, RenderFacts, SettleFacts, SettleMark, SettleNeed, SettleProbe, SolveBadge,
    SolveFacts, TierLessonNeed, TierLessonReadback, TraceState, VerdictFacts, authored_girdle_need,
    authored_path_entry_need, authored_tier_need, before_deadline, settle_step,
};

/// The latest accepted stable trace frame of this window. UI thread only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn accepted_live_frame() -> Option<TraceFrame> {
    crate::bridge::render_thread::accepted_live_frame()
}

/// What the wait for the traced picture of a step saw when it ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderWait {
    /// The picture is not a traced view, so no frame is expected.
    #[default]
    NotExpected,
    /// The picture is a traced view that should have its frame, and the frame did not land.
    Pending,
    /// The tracer refused the scene, so there is no picture of it.
    Refused,
    /// The traced picture of the current scene landed.
    Landed,
    /// The scene changed after its picture landed.
    Moved,
}

/// How the solve of a step ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SolveSeen {
    /// No solve is left running and none was given up.
    #[default]
    Settled,
    /// A solve was still running.
    Running,
    /// A solve ran and ended without a result: the design is left "Not solved".
    Canceled,
    /// Another solve started or landed while the step was settling.
    Late,
}

/// How the verdict of a step ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerdictSeen {
    /// The badge describes the design, or there is nothing to judge.
    #[default]
    Current,
    /// The verdict worker was still busy.
    Busy,
    /// The badge still describes an earlier design although the design is solved.
    Stale,
}

/// What the settle waits of a step saw when they ended (their caps expired or their conditions
/// held).
#[derive(Clone, Copy, Debug, Default)]
pub struct SettleSeen {
    /// The solve.
    pub solve: SolveSeen,
    /// The verdict.
    pub verdict: VerdictSeen,
    /// What the wait for the traced picture saw.
    pub render: RenderWait,
}

/// Why the step's outcome was not reached, or `None` when it was.
///
/// An expired wait is a failed lesson and never a picture "taken as it is".
#[must_use]
pub const fn settle_failure(seen: SettleSeen) -> Option<&'static str> {
    match seen.solve {
        SolveSeen::Running => return Some("the solve was still running when its wait expired"),
        SolveSeen::Canceled => return Some("the solve ended without a result"),
        SolveSeen::Late => return Some("another solve started while the step was settling"),
        SolveSeen::Settled => {}
    }
    match seen.verdict {
        VerdictSeen::Busy => {
            return Some("the verdict was still being worked out when its wait expired");
        }
        VerdictSeen::Stale => return Some("the verdict is still the one of an earlier design"),
        VerdictSeen::Current => {}
    }
    match seen.render {
        RenderWait::Pending => {
            Some("the traced picture had no finished frame when its wait expired")
        }
        RenderWait::Refused => Some("the tracer refused the scene"),
        RenderWait::Moved => Some("the scene changed after its frame landed"),
        RenderWait::NotExpected | RenderWait::Landed => None,
    }
}

/// Whether a result counter moved past the value read before the action.
///
/// Comparing counters, not a transient "busy" flag, counts a result that landed between two
/// polling ticks.
#[must_use]
pub const fn new_generation(before: usize, now: usize) -> bool {
    now > before
}

/// Whether File > Open opened exactly the file asked for.
///
/// One more design file was opened since
/// the receipts `before` were read, and the newest one is `requested` (separators and letter case
/// of a Windows path do not matter).
///
/// # Errors
///
/// What the receipts show instead.
pub fn open_receipt(requested: &str, before: &[String], after: &[String]) -> Result<(), String> {
    let key = |path: &str| path.replace('\\', "/").to_lowercase();
    if after.len() <= before.len() {
        return Err(format!(
            "File > Open opened no design file (asked for {requested:?})"
        ));
    }
    if after.len() != before.len() + 1 {
        return Err(format!(
            "File > Open opened {} design files, not one (asked for {requested:?})",
            after.len() - before.len()
        ));
    }
    let opened = after.last().map_or("", String::as_str);
    if key(opened) != key(requested) {
        return Err(format!("File > Open opened {opened:?}, not {requested:?}"));
    }
    Ok(())
}

/// The `CrystalAxisModel.active_preset` a Crystal Axis preset button lights when it is pressed:
/// 0 to 2 for the three geometry presets, then 3 plus the position among the color presets.
#[must_use]
pub fn expected_axis_preset(label: &str, color_presets: &[String]) -> Option<i32> {
    let geometry = ["Through the Table", "In the Table Plane", "Along the Width"];
    if let Some(position) = geometry.iter().position(|name| *name == label) {
        return i32::try_from(position).ok();
    }
    let position = color_presets.iter().position(|name| name == label)?;
    i32::try_from(position).ok()?.checked_add(3)
}

/// Whether the Optical diagnostics hover text read after a pointer move is a fresh readout.
///
/// It is a full center-ray readout: the text changed because of THIS move (`changed`, and it differs from the
/// one read before), and it has the entry, exit and reflection parts.
#[must_use]
pub fn hover_readout_fresh(previous: &str, now: &str, changed: bool) -> bool {
    changed
        && now != previous
        && !now.is_empty()
        && !now.contains("No Center-Ray Hit")
        && (now.contains(" (Center Ray)") || now.contains(" (Mixed Subpixel Surfaces)"))
        && now.contains(" | Exit ")
        && now.contains(" Reflections ")
}

/// The position of the From variant entry for `name`.
///
/// It is the entry that reads exactly `name`, else
/// the only entry that starts with it. A missing entry is an error (no other variant stands in
/// for it), and so is a name that two longer entries share (the first would hide the second).
///
/// # Errors
///
/// What is wrong with the list.
pub fn variant_index(labels: &[String], name: &str) -> Result<i32, String> {
    let at = |position: usize| {
        i32::try_from(position).map_err(|_| "the From variant list is too long".to_owned())
    };
    if let Some(position) = labels.iter().position(|label| label == name) {
        return at(position);
    }
    let starts: Vec<usize> = labels
        .iter()
        .enumerate()
        .filter(|(_, label)| label.starts_with(name))
        .map(|(position, _)| position)
        .collect();
    match starts.as_slice() {
        [] => Err(format!("the From variant list has no {name:?} entry")),
        [only] => at(*only),
        several => Err(format!(
            "the From variant list has {} entries starting with {name:?}, so none is the one asked for",
            several.len()
        )),
    }
}

/// The number in a displayed angle (`41`, `41.00`, `41°`).
#[must_use]
pub fn displayed_angle(text: &str) -> Option<f64> {
    let number: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
        .collect();
    number.parse().ok()
}

/// Whether a batch Offset of `offset` degrees did what it says: every ticked row (`true`) shows
/// its old angle plus the offset, every other row is untouched, and no row came or went.
#[must_use]
pub fn offset_applied(before: &[(bool, String)], after: &[String], offset: f64) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|((ticked, old), now)| {
            if !*ticked {
                return old == now;
            }
            match (displayed_angle(old), displayed_angle(now)) {
                (Some(old), Some(now)) => (now - (old + offset)).abs() < 0.01,
                _ => false,
            }
        })
}

/// Whether the rows left after a batch Delete are exactly the unticked rows, in their order.
#[must_use]
pub fn survivors_are_unticked(before: &[(bool, String)], after: &[String]) -> bool {
    let kept: Vec<&String> = before
        .iter()
        .filter(|(ticked, _)| !*ticked)
        .map(|(_, name)| name)
        .collect();
    kept.len() == after.len() && kept.iter().zip(after).all(|(left, right)| *left == right)
}


/// Whether Accept stored the fit: the wizard reports the result accepted, and the plan holds a
/// stored color with as many zones as the fit found.
///
/// # Errors
///
/// What is missing, as a sentence.
pub fn acceptance_stored(
    wizard_accepted: bool,
    stored_zones: Option<usize>,
    fitted_zones: usize,
) -> Result<(), String> {
    if !wizard_accepted {
        return Err("the wizard does not show the result as accepted".to_owned());
    }
    match stored_zones {
        None => Err("the saved plan holds no rough color after Accept".to_owned()),
        Some(stored) if stored != fitted_zones => Err(format!(
            "the saved plan holds {stored} zone(s), the fit found {fitted_zones}"
        )),
        Some(_) => Ok(()),
    }
}

/// Whether a wizard fit explains its photos.
///
/// The pixel-weighted whitened residual is finite and
/// not above `bound` (a fit that matches the noise has about 1). The colors found can agree with
/// the input by chance while the render does not; this is the second half of the verdict.
///
/// # Errors
///
/// The residual and the bound, as a sentence.
pub fn fit_residual_bounded(residual_rms: f64, bound: f64) -> Result<(), String> {
    if residual_rms.is_finite() && residual_rms <= bound {
        Ok(())
    } else {
        Err(format!(
            "the fit leaves a residual of {residual_rms:.2} noise units, more than the {bound:.2} a fit of these photos may leave"
        ))
    }
}

/// The wheel delta (logical pixels) that moves the camera from `distance` to `fit`, as
/// `zoom_step` applies it: the distance is multiplied by `1 - ZOOM_FRACTION_PER_PIXEL * delta`.
#[must_use]
pub fn wheel_to_fit(distance: f32, fit: f32) -> f32 {
    (1.0 - fit / distance.max(f32::MIN_POSITIVE))
        / pleochroma_solid::preview::camera::ZOOM_FRACTION_PER_PIXEL
}

/// Whether the camera read back the target angles and a distance within 8 % of `fit`.
#[must_use]
pub fn framing_reached(pose: (f32, f32, f32), target: (f32, f32), fit: f32) -> bool {
    let (yaw, pitch, distance) = pose;
    (yaw - target.0).abs() <= 0.04
        && (pitch - target.1).abs() <= 0.04
        && (distance - fit).abs() / fit.max(1e-6) <= 0.08
}
