//! Detach pressed right after a wheel nudge: the nudge lands first.

use super::{angle_rows, require};
use crate::support::app::pump;
use pleochroma_cut::{EditorModel, MainWindow, harness_support};
use slint::{ComponentHandle, Model};

pub(super) fn detach_applies_a_waiting_nudge_first(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let [(row, _, before), _] = angle_rows(ui)?;
    let at = usize::try_from(row).map_err(|e| e.to_string())?;
    let mark = harness_support::message_mark();
    editor.invoke_nudge_angle(row, 0.125);
    editor.invoke_toggle_detach(row);
    pump(100);
    let tier = editor
        .get_tiers()
        .row_data(at)
        .ok_or("the nudged tier disappeared")?;
    let angle = tier
        .angle_full
        .parse::<f64>()
        .map_err(|e| e.to_string())?
        .abs();
    require(
        angle.to_bits() == (before + 0.125).to_bits(),
        "the waiting nudge did not land",
    )?;
    require(tier.is_detached, "the tier was not detached")?;
    let said = harness_support::messages_since(mark);
    require(
        said.iter()
            .any(|message| message.text.starts_with("Detached ")),
        "Detach did not say what it did",
    )?;
    require(
        !said
            .iter()
            .any(|message| message.text.contains("older design revision")),
        "the nudge was dropped as old",
    )
}
