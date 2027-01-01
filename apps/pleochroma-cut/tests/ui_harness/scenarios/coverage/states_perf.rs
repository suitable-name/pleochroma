//! Performance graph states: a ready sweep result and the custom video resolution fields.
//!
//! Proves: in each state every enabled button and check box of the scope is pressed once and
//! every field is touched (the engine of `overlays.rs`), after the state's `open` function
//! reached the page the way a user does: the dialog through `TiltModel`, the
//! custom video resolution through `TiltVideoExportModel` and the "Export Tilt Video" header.

use super::{
    super::{Piece, existing_install},
    common,
    overlay_states::{
        Base, DENY_VIDEO, Scope, State, edit_tab, list_of, press_and_scroll, press_until,
        state, to_mark,
    },
    state_pieces,
};
use crate::support::{HarnessApp, app::pump, driving, reach, waits::WORKER};
use pleochroma_cut::{
    TiltExtraCurve, TiltExtraCurves, TiltModel, TiltVideoExportModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The pieces of this file: one `overlay:perf:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    state_pieces("perf", existing_install, perf_states)
}

/// Opens the tilt dialog and waits for the sweep of the design, so Copy and Inspect are enabled
/// and Copy has measurements of the stone on screen.
fn ready_dialog(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    let tilt = a.ui().global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    reach("the sweep of the design is ready", WORKER, || {
        tilt.get_graph_brilliance_extra_axes().row_count() >= 4
            && !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale()
    })?;
    // Further curves, so that the four Advanced switches of the dialog are enabled.
    let flat = TiltExtraCurve {
        strokes: list_of(vec!["M 0 50 L 100 50".into(); 4]),
        ..TiltExtraCurve::default()
    };
    tilt.set_extra_curves(TiltExtraCurves {
        head_shadow: flat,
        ..TiltExtraCurves::default()
    });
    pump(400);
    // Press the two ready-only controls directly, so their activation does not depend on the
    // dialog's header Close not being reached first by the click pass.
    press_until(
        a,
        Control::named("Optical Diagnostics at Hovered Pose"),
        "the diagnostics follow the pointer",
        || tilt.get_hover_diagnostics(),
    )?;
    drop(harness_support::take_clipboard_writes());
    let mut copied = false;
    press_until(
        a,
        Control::named("Copy Measured Tilt Data"),
        "the tilt data is on the clipboard",
        || {
            copied |= !harness_support::take_clipboard_writes().is_empty();
            copied
        },
    )?;
    pump(200);
    Ok(())
}

/// Opens the tilt dialog with "Export Tilt Video" expanded on the Custom resolution and scrolls
/// the dialog's body until the custom width and height spin boxes are inside the clip.
fn custom_resolution(a: &HarnessApp) -> Result<(), String> {
    let width = Control::named("Video Width in Pixels").role(AccessibleRole::Spinbox);
    let height = Control::named("Video Height in Pixels").role(AccessibleRole::Spinbox);
    to_mark(a, width, |a| {
        edit_tab(a);
        a.ui().global::<TiltModel>().invoke_toggle_dialog();
        pump(300);
        let video = a.ui().global::<TiltVideoExportModel>();
        video.set_resolution_preset(video.invoke_custom_resolution_index());
        video.set_show_values(true);
        common::require(
            video.get_resolution_preset() == video.invoke_custom_resolution_index(),
            "the custom resolution is not chosen",
        )?;
        // The dialog is at most 720 px tall: the header of the section starts below its clip.
        let header = Control::named("Export Tilt Video");
        driving::scroll_to(a, "PerformanceGraphDialog", header)?;
        press_and_scroll(a, header, "PerformanceGraphDialog", width)?;
        driving::scroll_to(a, "PerformanceGraphDialog", height)
    })
}

fn perf_states() -> Vec<State> {
    vec![
        state(
            "Performance graph, ready result",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_VIDEO,
            |a| to_mark(a, Control::named("Copy Measured Tilt Data"), ready_dialog),
        ),
        state(
            "Performance graph, video settings, custom resolution",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_VIDEO,
            custom_resolution,
        ),
    ]
}
