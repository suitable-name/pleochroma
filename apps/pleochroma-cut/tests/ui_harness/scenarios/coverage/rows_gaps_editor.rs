//! Hand-written rows for callbacks that the generated tables have no row for.
//!
//! The Baseline strip's three buttons, the Frosted checkbox and the facet chips' frost button,
//! the Optical Diagnostics overlay's `invalidate`, `refresh`, `hover`, `look_at_design`,
//! `show_layer` and `enabled_changed`, Stop After This Job,
//! the Preview Backdrop pills and the Performance graph's `cancel_hover`.
//!
//! Every row is a CHECKED row (`rows_checked.rs` style): it calls the callback in a state where it
//! does something and asserts what the handler leaves behind. The pointer read-out gets a small
//! seeded map, since no render produces one here. Where the state cannot make the handler act
//! (no queue is running) the asserted effect is the absence of one, like the cancel rows of
//! `rows_checked.rs`.

use super::{
    table::{Invoke, Row, Setup},
};
use crate::support::{
    self,
    app::{pump, wait_until},
};
use pleochroma_cut::*;
use pleochroma_editor::guide::viewing_events::OPTICAL_DIAGNOSTICS_ENABLED;
use slint::{ComponentHandle, Model};
use std::time::Duration;

// ---------------------------------------------------------------------------------------------
// Editor group: the Baseline strip
// ---------------------------------------------------------------------------------------------

/// Set as Baseline: the effect is the "Baseline set" toast, raised at the press, and the strip
/// holding a Baseline.
fn baseline_set(ui: &MainWindow) -> Result<(), String> {
    let mark = harness_support::message_mark();
    ui.global::<BaselineModel>().invoke_set_baseline();
    if !wait_until(Duration::from_secs(20), || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.starts_with("Baseline set"))
    }) {
        return Err(format!(
            "Set as Baseline raised no \"Baseline set\" toast within 20 s (toast: {:?})",
            ui.get_toast_message().as_str()
        ));
    }
    let strip = ui.global::<BaselineModel>();
    if !wait_until(Duration::from_secs(5), || strip.get_has_baseline()) {
        return Err("the Baseline strip does not hold the Baseline that was set".to_owned());
    }
    // The strip scores a newly set Baseline on its worker; wait until it is at rest so the
    // next row starts from a quiet strip with no "Scoring the Baseline..." note.
    if !wait_until(Duration::from_secs(60), || {
        pleochroma_cut::gui::harness_baseline_at_rest()
            && strip.get_card_compared()
            && strip.get_note().is_empty()
    }) {
        return Err(format!(
            "the Baseline was still scoring 60 s after it was set (at rest {}, note {:?})",
            pleochroma_cut::gui::harness_baseline_at_rest(),
            strip.get_note()
        ));
    }
    Ok(())
}

/// Compare...: opens the tier-by-tier comparison of the Baseline with the design now (the
/// Retarget dialog's compare page, `RetargetModel.compare_open`). A design that is opened holds a
/// Baseline already, so the button has something to compare.
fn baseline_compare(ui: &MainWindow) -> Result<(), String> {
    let retarget = ui.global::<RetargetModel>();
    retarget.set_compare_open(false);
    ui.global::<EditorModel>().invoke_compare_to_snapshot();
    let shown = wait_until(Duration::from_secs(20), || retarget.get_compare_open());
    retarget.set_compare_open(false);
    pump(100);
    if shown {
        Ok(())
    } else {
        Err(format!(
            "Compare... opened no comparison within 20 s (toast: {:?})",
            ui.get_toast_message().as_str()
        ))
    }
}

/// Measure Tilt: the first call asks for the measurement (the button turns into Stop, or the strip
/// says why it cannot start), the second call is the Stop press and ends it again. A tilt
/// measurement that was started is stopped at once, so no long job is left behind. The
/// strip starts at rest with no note, so an old note is no reaction.
fn baseline_measure_tilt(ui: &MainWindow) -> Result<(), String> {
    let strip = ui.global::<BaselineModel>();
    // A note that was already there would be taken for the reaction.
    if strip.get_measuring_tilt() || !strip.get_note().is_empty() {
        return Err(format!(
            "the strip was not at rest before the press (measuring {}, note {:?})",
            strip.get_measuring_tilt(),
            strip.get_note()
        ));
    }
    strip.invoke_measure_tilt();
    let reacted = wait_until(Duration::from_secs(5), || {
        strip.get_measuring_tilt() || !strip.get_note().is_empty()
    });
    if strip.get_measuring_tilt() {
        strip.invoke_measure_tilt();
        if !wait_until(Duration::from_secs(15), || !strip.get_measuring_tilt()) {
            return Err("the Stop press did not end the tilt measurement within 15 s".to_owned());
        }
    }
    if reacted {
        Ok(())
    } else {
        Err("Measure Tilt changed neither the button nor the strip's note".to_owned())
    }
}

// ---------------------------------------------------------------------------------------------
// Editor group: frosting
// ---------------------------------------------------------------------------------------------

/// How the design frosts tier 0, as the tier table's row says it ("" polished).
fn tier0_frosting(ui: &MainWindow) -> String {
    ui.global::<EditorModel>()
        .get_tiers()
        .row_data(0)
        .map_or_default(|row| row.frosting_text.to_string())
}

/// The inspector's Frosted checkbox: tier 0 frosted as a whole, then polished again. Tier 0
/// is polished first, so "Frosted" is the handler's own.
fn tier_frosted(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    // The before state is polished, so "Frosted" is the handler's own.
    if !tier0_frosting(ui).is_empty() {
        return Err(format!(
            "tier 0 is already {:?} before the Frosted box is ticked",
            tier0_frosting(ui)
        ));
    }
    editor.invoke_set_tier_frosted(0, true);
    if !wait_until(Duration::from_secs(8), || tier0_frosting(ui) == "Frosted") {
        return Err(format!(
            "Frosted on tier 0 shows {:?} in the tier table, not \"Frosted\"",
            tier0_frosting(ui)
        ));
    }
    editor.invoke_set_tier_frosted(0, false);
    if wait_until(Duration::from_secs(8), || tier0_frosting(ui).is_empty()) {
        Ok(())
    } else {
        Err(format!(
            "unticking Frosted left tier 0 at {:?}",
            tier0_frosting(ui)
        ))
    }
}

/// A facet chip's frost button: the first facet of tier 0 frosted, then polished.
fn facet_frosted(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let first = editor
        .get_tiers()
        .row_data(0)
        .ok_or("the editor lists no tier")?;
    let position: f32 = first
        .indices_full
        .replace(',', " ")
        .split_whitespace()
        .next()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| format!("tier 0 lists no facet position ({:?})", first.indices_full))?;
    if !tier0_frosting(ui).is_empty() {
        return Err(format!(
            "tier 0 is already {:?} before a facet is frosted",
            tier0_frosting(ui)
        ));
    }
    editor.invoke_toggle_facet_frosted(0, position);
    if !wait_until(Duration::from_secs(8), || !tier0_frosting(ui).is_empty()) {
        return Err(format!(
            "frosting the facet at {position} left tier 0 polished in the tier table"
        ));
    }
    editor.invoke_toggle_facet_frosted(0, position);
    if wait_until(Duration::from_secs(8), || tier0_frosting(ui).is_empty()) {
        Ok(())
    } else {
        Err(format!(
            "toggling the facet at {position} again left tier 0 at {:?}",
            tier0_frosting(ui)
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// Editor group: the Optical Diagnostics overlay and the Performance graph
// ---------------------------------------------------------------------------------------------

/// Puts a map on show (`ready` and a readout) on an overlay that is on and shown, as a finished
/// diagnostic pass leaves the model. Returns the two values to put back: the enable switch and
/// the view mode.
fn optical_with_map(ui: &MainWindow) -> (OpticalModel<'_>, bool, i32) {
    let optical = ui.global::<OpticalModel>();
    let views = ui.global::<SolidPreviewModel>();
    let before = (optical.get_enabled(), views.get_view_mode());
    optical.set_enabled(true);
    views.set_view_mode(1);
    optical.set_ready(true);
    optical.set_hover_text("harness readout".into());
    (optical, before.0, before.1)
}

/// The pointer-down and resize handlers' `invalidate`: the old map is hidden at once.
fn optical_invalidate(ui: &MainWindow) -> Result<(), String> {
    let (optical, enabled, view_mode) = optical_with_map(ui);
    optical.invoke_invalidate();
    // Read before any pump, so that a beat cannot do the work of the handler.
    let left = optical.get_ready() || !optical.get_hover_text().is_empty();
    optical.set_enabled(enabled);
    ui.global::<SolidPreviewModel>().set_view_mode(view_mode);
    if left {
        return Err("invalidate left the old diagnostic map and its readout showing".to_owned());
    }
    Ok(())
}

/// Refresh Diagnostic Map: the controller drops what it traced and the map is hidden until the
/// next pass.
fn optical_refresh(ui: &MainWindow) -> Result<(), String> {
    let (optical, enabled, view_mode) = optical_with_map(ui);
    optical.invoke_refresh();
    let left = optical.get_ready() || !optical.get_hover_text().is_empty();
    optical.set_enabled(enabled);
    ui.global::<SolidPreviewModel>().set_view_mode(view_mode);
    if left {
        return Err("refresh left the old diagnostic map and its readout showing".to_owned());
    }
    Ok(())
}

/// The pointer over the picture reads the pixel under it, on a seeded map of two pixels, and
/// nothing outside of it.
fn optical_hover(ui: &MainWindow) -> Result<(), String> {
    let optical = ui.global::<OpticalModel>();
    if !harness_support::seed_optical_map() {
        return Err("no window to seed the diagnostic map into".to_owned());
    }
    optical.set_ready(true);
    // Read without a pump: a beat would hide the map of an overlay that is switched off.
    let read = |u: f32| {
        optical.invoke_hover(u, 0.5);
        optical.get_hover_text().to_string()
    };
    let (left, right, outside) = (read(0.25), read(0.75), read(1.5));
    // Drops the seeded map again.
    optical.invoke_refresh();
    optical.set_ready(false);
    if !left.starts_with("W 100.0% \u{b7} E 0.0% \u{b7} B 0.0%") {
        return Err(format!("the left pixel reads {left:?}"));
    }
    if !right.starts_with("W 0.0% \u{b7} E 0.0% \u{b7} B 100.0%") {
        return Err(format!("the right pixel reads {right:?}"));
    }
    if !outside.is_empty() {
        return Err(format!("beside the map the read-out is {outside:?}"));
    }
    Ok(())
}

/// Look at This Design: the press starts the look or says under the button why not, and the look
/// ends with a stack or a note.
fn optical_look_at_design(ui: &MainWindow) -> Result<(), String> {
    let optical = ui.global::<OpticalModel>();
    optical.invoke_look_at_design();
    if !(optical.get_pattern_looking()
        || optical.get_pattern_sensed()
        || !optical.get_pattern_note().is_empty())
    {
        return Err("Look at This Design neither started a look nor said why not".to_owned());
    }
    support::reach("the look has ended", Duration::from_secs(60), || {
        !optical.get_pattern_looking()
    })?;
    if optical.get_pattern_sensed() || !optical.get_pattern_note().is_empty() {
        Ok(())
    } else {
        Err("the look ended without a stack and without a note".to_owned())
    }
}

/// The link of a layer: the press starts a look, switches the layer on or says why not, and a
/// look it started ends.
fn optical_show_layer(ui: &MainWindow) -> Result<(), String> {
    let optical = ui.global::<OpticalModel>();
    optical.invoke_show_layer(1);
    if !(optical.get_pattern_looking()
        || optical.get_viewer_reflection()
        || !optical.get_pattern_note().is_empty())
    {
        return Err("The link neither started a look, switched the layer on nor said why not".to_owned());
    }
    support::reach("the look has ended", Duration::from_secs(60), || {
        !optical.get_pattern_looking()
    })?;
    if optical.get_pattern_sensed() || !optical.get_pattern_note().is_empty() {
        Ok(())
    } else {
        Err("the look ended without a stack and without a note".to_owned())
    }
}

/// Enable Optical Diagnostics changed: the beat wakes and an open lesson hears of it.
fn optical_enabled_changed(ui: &MainWindow) -> Result<(), String> {
    let heard = || {
        harness_support::tutorial_events()
            .iter()
            .filter(|event| *event == OPTICAL_DIAGNOSTICS_ENABLED)
            .count()
    };
    let before = heard();
    ui.global::<OpticalModel>().invoke_enabled_changed(true);
    if !harness_support::optical_beat_runs() {
        return Err("enabled_changed did not wake the beat".to_owned());
    }
    if heard() == before + 1 {
        Ok(())
    } else {
        Err("enabled_changed did not report the switching on".to_owned())
    }
}

/// The dialog closing: the hover picture and the inspection end.
fn tilt_cancel_hover(ui: &MainWindow) -> Result<(), String> {
    let tilt = ui.global::<TiltModel>();
    tilt.set_hover_ready(true);
    tilt.set_hover_inspect(true);
    tilt.set_hover_status("Updating".into());
    tilt.invoke_cancel_hover();
    pump(60);
    if tilt.get_hover_ready() {
        Err("cancel_hover left the hover picture marked ready".to_owned())
    } else if tilt.get_hover_inspect() {
        Err("cancel_hover left the inspection on".to_owned())
    } else if tilt.get_hover_status() != "" {
        Err("cancel_hover left the status text".to_owned())
    } else {
        Ok(())
    }
}

const GAPS_EDITOR_CHECKED: &[Row] = checked_rows!(Editor, false;
    BaselineModel.set_baseline => baseline_set;
    EditorModel.compare_to_snapshot => baseline_compare;
    BaselineModel.measure_tilt => baseline_measure_tilt;
    EditorModel.set_tier_frosted => tier_frosted;
    EditorModel.toggle_facet_frosted => facet_frosted;
    OpticalModel.invalidate => optical_invalidate;
    OpticalModel.refresh => optical_refresh;
    OpticalModel.hover => optical_hover;
    OpticalModel.look_at_design => optical_look_at_design;
    OpticalModel.show_layer => optical_show_layer;
    OpticalModel.enabled_changed => optical_enabled_changed;
    TiltModel.cancel_hover => tilt_cancel_hover;
);

// ---------------------------------------------------------------------------------------------
// Startup group
// ---------------------------------------------------------------------------------------------

/// Stop After This Job with no queue running: no job to stop after, so the flag stays down
/// and no toast says otherwise.
fn stop_after_current(ui: &MainWindow) -> Result<(), String> {
    let mark = harness_support::message_mark();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.invoke_toggle_stop_after_current();
    pump(100);
    if jobs.get_stop_after_current() {
        return Err("Stop After This Job was set with no queue running".to_owned());
    }
    let said = harness_support::messages_since(mark);
    if !said.is_empty() {
        return Err(format!(
            "Stop After This Job raised a toast with no queue running: {said:?}"
        ));
    }
    Ok(())
}

/// A Preview Backdrop pick (3 is Black): the model and the preview renderer follow, then the
/// default (1, Grey) is put back.
fn thumbnail_backdrop(ui: &MainWindow) -> Result<(), String> {
    let settings = ui.global::<SettingsModel>();
    for (name, index) in [("Black", 3), ("Gray", 1)] {
        settings.invoke_thumbnail_backdrop_selected(index);
        pump(100);
        let shown = settings.get_thumbnail_backdrop_index();
        let drawn = harness_support::preview_backdrop();
        if (shown, drawn) != (index, index) {
            return Err(format!(
                "picking {name} left the backdrop index at {shown} and the renderer at {drawn}"
            ));
        }
    }
    Ok(())
}

const GAPS_STARTUP_CHECKED: &[Row] = checked_rows!(Startup, false;
    RenderJobsModel.toggle_stop_after_current => stop_after_current;
    SettingsModel.thumbnail_backdrop_selected => thumbnail_backdrop;
);

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    [GAPS_EDITOR_CHECKED, GAPS_STARTUP_CHECKED]
        .into_iter()
        .flatten()
        .collect()
}
