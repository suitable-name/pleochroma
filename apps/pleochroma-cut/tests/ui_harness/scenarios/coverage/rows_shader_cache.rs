//! The checked row of the startup shader cache card's callback (`ShaderCacheModel`).
//!
//! Under the harness seams no build starts by itself. The row runs the card's real watcher on a
//! build that only reports its progress, and presses Hide while that build still runs.

use super::table::{Invoke, Row, Setup};
use crate::support::{self, app::pump, reach, waits::WORKER};
use pleochroma_cut::*;
use slint::ComponentHandle;
use std::time::Duration;

/// Hide takes the card away, and the build that still runs does not bring it back.
fn hide_takes_the_card_away(ui: &MainWindow) -> Result<(), String> {
    let build = harness_support::report_a_build(ui);
    let model = ui.global::<ShaderCacheModel>();
    reach("the shader cache card is up", WORKER, || model.get_visible())?;
    let steps = model.get_path_text();
    if steps != "3 of 9" {
        return Err(format!("the card counts {steps:?}, not \"3 of 9\""));
    }
    model.invoke_hide();
    if model.get_visible() {
        return Err("Hide left the card up".to_owned());
    }
    // The build still runs, and the watcher looks every 200 ms.
    support::stays("the hidden card stays away", Duration::from_millis(700), || {
        !model.get_visible()
    })?;
    drop(build);
    // The watcher sees the end and stops.
    pump(300);
    Ok(())
}

const SHADER_CACHE_CHECKED: &[Row] = checked_rows!(Startup, true;
    ShaderCacheModel.hide => hide_takes_the_card_away;
);

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    SHADER_CACHE_CHECKED.iter().collect()
}
